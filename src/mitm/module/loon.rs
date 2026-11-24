//! Port of lib/common/loon_rewrite.dart (v0.9.4): Loon's
//! `request|response if <condition> then <actions>` lines as the lines of
//! the Core's lists, and Loon / Stash JSON edits as jq.
use super::field;
use std::sync::LazyLock;

/// What a conditional line becomes. Map Local entries and scripts come back
/// unwritten, as the module parser places their files.
#[derive(Debug, Default)]
pub(super) struct LoonRewrite {
    pub url_rewrite: Vec<String>,
    pub header_rewrite: Vec<String>,
    pub body_rewrite: Vec<String>,
    pub map_local: Vec<LoonLocal>,
    pub request_body_mock: Vec<LoonLocal>,
    pub scripts: Vec<LoonScript>,
}

/// A Map Local or request body mock line: its URL pattern, the request head
/// it is conditioned on, and its parameters.
#[derive(Debug)]
pub(super) struct LoonLocal {
    pub pattern: String,
    pub head: Option<String>,
    pub params: Vec<(String, String)>,
}

#[derive(Debug)]
pub(super) struct LoonScript {
    pub path: String,
    pub tag: String,
    pub fields: Vec<(&'static str, String)>,
}

impl LoonScript {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    /// The line is not one Loon's grammar gives.
    Unreadable,
    /// It reads, but asks for a condition or action the Core cannot run.
    Unsupported,
}
use Failure::{Unreadable, Unsupported};

/// loonContentTypes: content types Loon names for mocks.
pub(super) fn content_type(name: &str) -> Option<&'static str> {
    Some(match name {
        "text" | "plain" => "text/plain; charset=utf-8",
        "json" => "application/json",
        "html" => "text/html; charset=utf-8",
        "javascript" => "application/javascript",
        "css" => "text/css",
        "xml" => "application/xml",
        "text/event-stream" => "text/event-stream",
        "form-data" => "multipart/form-data",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "tiff" => "image/tiff",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        _ => return None,
    })
}

pub(super) fn translate(line: &str) -> Result<LoonRewrite, Failure> {
    let tokens = lex(line).ok_or(Unreadable)?;
    Translator {
        reader: Reader { tokens, at: 0 },
        response: false,
        url: String::new(),
        head: None,
        response_head: None,
        capture: None,
    }
    .translate()
}

/// Dart's RegExp.escape: `( ) [ ] { } ? * + . ^ $ | \`.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "([)}{]?*+.^$|\\".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn json_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Word,
    Variable,
    Str,
    Regex,
    Number,
    Symbol,
    Json,
}

#[derive(Clone, Debug)]
struct Token {
    kind: Kind,
    text: String,
    flags: String,
}

impl Token {
    fn new(kind: Kind, text: impl Into<String>) -> Self {
        Token { kind, text: text.into(), flags: String::new() }
    }
    fn is_symbol(&self, symbol: &str) -> bool {
        self.kind == Kind::Symbol && self.text == symbol
    }
    fn is_word(&self, word: &str) -> bool {
        self.kind == Kind::Word && self.text == word
    }
}

const SYMBOLS: [&str; 11] = ["==", "~=", "&&", "||", "(", ")", ",", "[", "]", "|", "="];

fn lex(line: &str) -> Option<Vec<Token>> {
    let bytes = line.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < line.len() {
        let c = bytes[i];
        if c == b' ' || c == b'\t' {
            i += 1;
        } else if line[i..].starts_with("${") {
            let end = i + line[i..].find('}')?;
            tokens.push(Token::new(Kind::Variable, &line[i + 2..end]));
            i = end + 1;
        } else if c == b'"' {
            let mut text = String::new();
            i += 1;
            loop {
                let ch = line[i..].chars().next()?;
                if ch == '"' {
                    break;
                }
                if ch == '\\' && i + 1 < line.len() {
                    let next = line[i + 1..].chars().next()?;
                    text.push(match next {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        other => other,
                    });
                    i += 1 + next.len_utf8();
                } else {
                    text.push(ch);
                    i += ch.len_utf8();
                }
            }
            tokens.push(Token::new(Kind::Str, text));
            i += 1;
        } else if c == b'`' {
            let mut text = String::new();
            i += 1;
            loop {
                if line[i..].starts_with("``") {
                    text.push('`');
                    i += 2;
                    continue;
                }
                let ch = line[i..].chars().next()?;
                if ch == '`' {
                    break;
                }
                text.push(ch);
                i += ch.len_utf8();
            }
            tokens.push(Token::new(Kind::Str, text));
            i += 1;
        } else if c == b'/' {
            let mut end = i + 1;
            while end < line.len() && bytes[end] != b'/' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            if end >= line.len() {
                return None;
            }
            let flags_len = bytes[end + 1..].iter().take_while(|b| matches!(b, b'i' | b'm' | b's')).count();
            tokens.push(Token {
                kind: Kind::Regex,
                text: line[i + 1..end].into(),
                flags: line[end + 1..end + 1 + flags_len].into(),
            });
            i = end + 1 + flags_len;
        } else if c == b'{' {
            let end = closing(line, i)?;
            tokens.push(Token::new(Kind::Json, &line[i..=end]));
            i = end + 1;
        } else if c == b'-' || c.is_ascii_digit() {
            let mut end = i + usize::from(c == b'-');
            let digits = bytes[end..].iter().take_while(|b| b.is_ascii_digit()).count();
            if digits == 0 {
                return None;
            }
            end += digits;
            if bytes.get(end) == Some(&b'.') {
                let fraction = bytes[end + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
                if fraction > 0 {
                    end += 1 + fraction;
                }
            }
            tokens.push(Token::new(Kind::Number, &line[i..end]));
            i = end;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let len = bytes[i..].iter().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')).count();
            tokens.push(Token::new(Kind::Word, &line[i..i + len]));
            i += len;
        } else {
            let symbol = SYMBOLS.into_iter().find(|s| line[i..].starts_with(s))?;
            tokens.push(Token::new(Kind::Symbol, symbol));
            i += symbol.len();
        }
    }
    Some(tokens)
}

/// The index of the brace closing the one at `start`, strings skipped.
fn closing(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let (mut depth, mut quoted, mut i) = (0, false, start);
    while i < bytes.len() {
        let c = bytes[i];
        if quoted {
            if c == b'\\' {
                i += 1;
            } else if c == b'"' {
                quoted = false;
            }
        } else if c == b'"' {
            quoted = true;
        } else if c == b'{' {
            depth += 1;
        } else if c == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

struct Reader {
    tokens: Vec<Token>,
    at: usize,
}

impl Reader {
    fn done(&self) -> bool {
        self.at == self.tokens.len()
    }
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }
    fn next(&mut self) -> Result<Token, Failure> {
        let token = self.tokens.get(self.at).cloned().ok_or(Unreadable)?;
        self.at += 1;
        Ok(token)
    }
    fn take_symbol(&mut self, symbol: &str) -> bool {
        let found = self.peek().is_some_and(|t| t.is_symbol(symbol));
        self.at += usize::from(found);
        found
    }
    fn take_word(&mut self, word: &str) -> bool {
        let found = self.peek().is_some_and(|t| t.is_word(word));
        self.at += usize::from(found);
        found
    }
    fn expect_symbol(&mut self, symbol: &str) -> Result<(), Failure> {
        if self.take_symbol(symbol) {
            Ok(())
        } else {
            Err(Unreadable)
        }
    }
}

/// One comparison of the condition.
#[derive(Clone, Debug, Default)]
struct Test {
    /// `url`, `method`, [STATUS], a header's name, or [HEAD].
    subject: String,
    regex: String,
    capture: Option<String>,
    /// The value `==` asks for.
    exact: Option<String>,
    within: Option<String>,
    lookahead: Option<String>,
    on_response: bool,
}

const STATUS: &str = ":status";
const HEAD: &str = ":head";
static HEADER_VARIABLE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r#"^(request|response)\.header\[['"](.+)['"]\]$"#).unwrap());
static HEADER_PREFIX: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^(request|response)\.header").unwrap());

#[derive(Clone, Debug)]
enum Arg {
    Token(Token),
    List(Vec<Arg>),
}

struct Translator {
    reader: Reader,
    response: bool,
    url: String,
    head: Option<String>,
    response_head: Option<String>,
    capture: Option<String>,
}

type Fields = Vec<(&'static str, String)>;

impl Translator {
    fn translate(mut self) -> Result<LoonRewrite, Failure> {
        let phase = self.reader.next()?;
        if !phase.is_word("request") && !phase.is_word("response") {
            return Err(Unreadable);
        }
        self.response = phase.text == "response";
        if !self.reader.take_word("if") {
            return Err(Unreadable);
        }
        let branches = self.or()?;
        self.condition(branches)?;
        if !self.reader.take_word("then") {
            return Err(Unreadable);
        }
        let mut out = LoonRewrite::default();
        loop {
            self.action(&mut out)?;
            if !self.reader.take_symbol("|") {
                break;
            }
        }
        if !self.reader.done() {
            self.with(&mut out)?;
        }
        Ok(out)
    }

    /// The disjunction, each branch a conjunction of tests.
    fn or(&mut self) -> Result<Vec<Vec<Test>>, Failure> {
        let mut branches = Vec::new();
        loop {
            branches.push(self.and()?);
            if !self.reader.take_symbol("||") {
                return Ok(branches);
            }
        }
    }

    fn and(&mut self) -> Result<Vec<Test>, Failure> {
        let mut tests = Vec::new();
        loop {
            if self.reader.take_symbol("(") {
                let mut inner = self.or()?;
                self.reader.expect_symbol(")")?;
                if inner.len() == 1 {
                    tests.append(&mut inner[0]);
                } else {
                    tests.push(alternation(&inner)?);
                }
            } else {
                tests.push(self.test()?);
            }
            if !self.reader.take_symbol("&&") {
                return Ok(tests);
            }
        }
    }

    fn test(&mut self) -> Result<Test, Failure> {
        let variable = self.reader.next()?;
        if variable.kind != Kind::Variable {
            return Err(Unreadable);
        }
        let header = HEADER_VARIABLE.captures(&variable.text);
        let on_response = variable.text == "response.status"
            || header.as_ref().is_some_and(|h| &h[1] == "response");
        if on_response && !self.response {
            return Err(Unreadable);
        }
        let subject = match variable.text.as_str() {
            "url" => "url".to_string(),
            "request.method" => "method".into(),
            "response.status" => STATUS.into(),
            text if HEADER_PREFIX.is_match(text) => header.as_ref().ok_or(Unreadable)?[2].to_string(),
            _ => return Err(Unsupported),
        };
        let operator = self.reader.next()?;
        let value = self.reader.next()?;
        let capture = if self.reader.take_word("as") { Some(self.reader.next()?.text) } else { None };
        let literal = if subject == STATUS { Kind::Number } else { Kind::Str };
        if operator.is_symbol("==") && value.kind == literal {
            return Ok(Test {
                regex: format!("^{}$", escape(&value.text)),
                exact: Some(value.text),
                subject,
                capture,
                on_response,
                ..Default::default()
            });
        }
        if operator.is_symbol("~=") && value.kind == Kind::Regex {
            let filler = match subject.as_str() {
                "method" => "[^ ]*",
                STATUS => r"\d*",
                _ => r"[^\r\n]*",
            };
            return Ok(Test {
                regex: scoped(&value.text, &value.flags),
                within: Some(within(&value.text, &value.flags, filler)),
                subject,
                capture,
                on_response,
                ..Default::default()
            });
        }
        Err(Unreadable)
    }

    fn condition(&mut self, mut branches: Vec<Vec<Test>>) -> Result<(), Failure> {
        let tests = if branches.len() == 1 { branches.pop().unwrap() } else { vec![alternation(&branches)?] };
        let urls: Vec<&Test> = tests.iter().filter(|t| t.subject == "url").collect();
        if urls.len() > 1 && urls.iter().any(|t| t.capture.is_some()) {
            return Err(Unsupported);
        }
        self.url = if urls.is_empty() { "^".into() } else { all_urls(&urls) };
        self.capture = if urls.len() == 1 { urls[0].capture.clone() } else { None };
        let others: Vec<&Test> = tests.iter().filter(|t| t.subject != "url").collect();
        if others.is_empty() {
            return Ok(());
        }
        if others.iter().any(|t| t.capture.is_some()) {
            return Err(Unsupported);
        }
        let head_of = |response: bool| {
            let parts: Vec<String> = others.iter().filter(|t| t.on_response == response).map(|t| lookahead(t)).collect();
            (!parts.is_empty()).then(|| format!("^{}", parts.concat()))
        };
        self.head = head_of(false);
        self.response_head = head_of(true);
        Ok(())
    }

    fn action(&mut self, out: &mut LoonRewrite) -> Result<(), Failure> {
        let name = self.reader.next()?;
        if name.kind != Kind::Word {
            return Err(Unreadable);
        }
        self.reader.expect_symbol("(")?;
        let mut args = Vec::new();
        if !self.reader.take_symbol(")") {
            loop {
                args.push(self.argument()?);
                if !self.reader.take_symbol(",") {
                    break;
                }
            }
            self.reader.expect_symbol(")")?;
        }
        let lists: Vec<&Vec<Arg>> = args.iter().filter_map(|a| if let Arg::List(l) = a { Some(l) } else { None }).collect();
        if !args.is_empty() && lists.len() == args.len() {
            let count = lists[0].len();
            if count == 0 || lists.iter().any(|l| l.len() != count) {
                return Err(Unreadable);
            }
            for i in 0..count {
                let one: Vec<Arg> = lists.iter().map(|l| l[i].clone()).collect();
                self.one(out, &name.text, &one)?;
            }
        } else if !lists.is_empty() {
            return Err(Unreadable);
        } else {
            self.one(out, &name.text, &args)?;
        }
        Ok(())
    }

    fn argument(&mut self) -> Result<Arg, Failure> {
        if self.reader.take_symbol("[") {
            let mut items = Vec::new();
            loop {
                items.push(self.argument()?);
                if !self.reader.take_symbol(",") {
                    break;
                }
            }
            self.reader.expect_symbol("]")?;
            return Ok(Arg::List(items));
        }
        let token = self.reader.next()?;
        match token.kind {
            Kind::Str | Kind::Regex | Kind::Number | Kind::Json => Ok(Arg::Token(token)),
            Kind::Word if matches!(token.text.as_str(), "true" | "false" | "null") => Ok(Arg::Token(token)),
            _ => Err(Unreadable),
        }
    }

    /// A string that may name the URL's captures, which only URL rewrites
    /// hand on, as `$n`.
    fn with_captures(&self, text: String, allowed: bool) -> Result<String, Failure> {
        let Some(name) = &self.capture else { return Ok(text) };
        if !text.contains(&format!("${{{name}.")) {
            return Ok(text);
        }
        if !allowed {
            return Err(Unsupported);
        }
        let pattern = regex::Regex::new(&format!(r"\$\{{{}\.(\d+)\}}", regex::escape(name))).map_err(|_| Unreadable)?;
        Ok(pattern.replace_all(&text, |c: &regex::Captures| format!("${}", &c[1])).into_owned())
    }

    fn phase(&self) -> &'static str {
        if self.response { "http-response" } else { "http-request" }
    }

    fn conditions(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(head) = &self.head {
            out.extend(["request-head".into(), field(head)]);
        }
        if let Some(head) = &self.response_head {
            out.extend(["response-head".into(), field(head)]);
        }
        out
    }

    fn one(&self, out: &mut LoonRewrite, name: &str, args: &[Arg]) -> Result<(), Failure> {
        let pattern = field(&self.url);
        if self.response_head.is_some() && !name.starts_with("response.") && name != "script" {
            return Err(Unsupported);
        }
        let url_rewrite = |target: String, kind: &str| match &self.head {
            None => format!("{pattern} {} {kind}", field(&target)),
            Some(head) => format!("{pattern} {} url-and-header {kind} {}", field(head), field(&target)),
        };
        match (name, args.len()) {
            ("url.replace", 1) => {
                let target = self.with_captures(text(&args[0])?, true)?;
                out.url_rewrite.push(url_rewrite(target, "header"));
            }
            ("redirect", 2) => {
                let code = status(&args[0])?;
                if code != 302 && code != 307 {
                    return Err(Unreadable);
                }
                let target = self.with_captures(text(&args[1])?, true)?;
                out.url_rewrite.push(url_rewrite(target, &code.to_string()));
            }
            ("reject" | "reject_img" | "reject_dict" | "reject_array" | "reject_video", 1 | 2) => {
                self.reject(out, name, args)?;
            }
            ("request.header.add" | "response.header.add", 2) => {
                let values = [text(&args[0])?, text(&args[1])?];
                self.header(out, name, "header-add", values)?;
            }
            ("request.header.set" | "response.header.set", 2) => {
                let (key, value) = (text(&args[0])?, text(&args[1])?);
                self.header(out, name, "header-del", [key.clone()])?;
                self.header(out, name, "header-add", [key, value])?;
            }
            ("request.header.del" | "response.header.del", 1) => {
                let values = [text(&args[0])?];
                self.header(out, name, "header-del", values)?;
            }
            ("request.header.replace" | "response.header.replace", 3) => {
                let values = [text(&args[0])?, regex(&args[1])?, text(&args[2])?];
                self.header(out, name, "header-replace-regex", values)?;
            }
            ("request.body.replace" | "response.body.replace", 2) => {
                self.phase_of(name)?;
                let mut line = vec![self.phase().to_string(), pattern.clone()];
                line.extend(self.conditions());
                line.push(field(&regex(&args[0])?));
                line.push(field(&self.with_captures(text(&args[1])?, false)?));
                out.body_rewrite.push(line.join(" "));
            }
            ("request.json.add" | "response.json.add", 2) => {
                let edit = json_edit("add", &path(&text(&args[0])?)?, Some(&self.json(&args[1])?), false)?;
                self.jq(out, name, edit)?;
            }
            ("request.json.replace" | "response.json.replace", 2) => {
                let edit = json_edit("replace", &path(&text(&args[0])?)?, Some(&self.json(&args[1])?), false)?;
                self.jq(out, name, edit)?;
            }
            ("request.json.delete" | "response.json.delete", 1) => {
                let edit = json_edit("del", &path(&text(&args[0])?)?, None, false)?;
                self.jq(out, name, edit)?;
            }
            ("request.json.jq" | "response.json.jq", 1) => {
                let expression = text(&args[0])?;
                self.jq(out, name, expression)?;
            }
            ("response.body.mock" | "response.body.mock_file", 2..=4) => {
                self.phase_of(name)?;
                if self.response_head.is_some() {
                    return Err(Unreadable);
                }
                let mut params = mock_data(name, args, 3)?;
                if args.len() > 2 {
                    params.push(("status-code".into(), status(&args[2])?.to_string()));
                }
                params.extend(content_type_of(args)?);
                out.map_local.push(self.local(params));
            }
            ("request.body.mock" | "request.body.mock_file", 2 | 3) => {
                self.phase_of(name)?;
                let mut params = mock_data(name, args, 2)?;
                params.extend(content_type_of(args)?);
                out.request_body_mock.push(self.local(params));
            }
            ("script", 1 | 2) => {
                let path = text(&args[0])?;
                let mut fields: Fields = vec![("type", self.phase().into()), ("pattern", self.url.clone())];
                if let Some(head) = &self.head {
                    fields.push(("request-head", head.clone()));
                }
                if let Some(head) = &self.response_head {
                    fields.push(("response-head", head.clone()));
                }
                if args.len() == 2 {
                    fields.push(("argument", argument_text(&args[1])?));
                }
                out.scripts.push(LoonScript { path, tag: String::new(), fields });
            }
            _ => return Err(Unsupported),
        }
        Ok(())
    }

    fn local(&self, params: Vec<(String, String)>) -> LoonLocal {
        LoonLocal { pattern: self.url.clone(), head: self.head.clone(), params }
    }

    fn reject(&self, out: &mut LoonRewrite, name: &str, args: &[Arg]) -> Result<(), Failure> {
        let code = status(&args[0])?;
        let body = if args.len() == 2 { Some(text(&args[1])?) } else { None };
        if body.is_some() && name != "reject" {
            return Err(Unreadable);
        }
        let url_type = match name {
            _ if code != 200 || body.is_some() => None,
            "reject_img" => Some("reject-img"),
            "reject_dict" => Some("reject-dict"),
            "reject_array" => Some("reject-array"),
            _ => Some("reject-200"),
        };
        if let (Some(head), Some(kind)) = (&self.head, url_type) {
            out.url_rewrite.push(format!("{} {} url-and-header {kind}", field(&self.url), field(head)));
            return Ok(());
        }
        let code = code.to_string();
        let params: Vec<(&str, String)> = match name {
            "reject_img" => vec![("data-type", "tiny-gif".into()), ("status-code", code)],
            "reject_dict" | "reject_array" => vec![
                ("data-type", "text".into()),
                ("data", if name == "reject_dict" { "{}" } else { "[]" }.into()),
                ("status-code", code),
                ("header", "Content-Type:application/json".into()),
            ],
            _ => vec![("data-type", "text".into()), ("data", body.unwrap_or_default()), ("status-code", code)],
        };
        out.map_local.push(self.local(params.into_iter().map(|(k, v)| (k.into(), v)).collect()));
        Ok(())
    }

    fn phase_of(&self, name: &str) -> Result<(), Failure> {
        if name.starts_with("response.") != self.response {
            return Err(Unreadable);
        }
        Ok(())
    }

    fn header<const N: usize>(&self, out: &mut LoonRewrite, name: &str, action: &str, values: [String; N]) -> Result<(), Failure> {
        self.phase_of(name)?;
        let mut line = vec![self.phase().to_string(), field(&self.url)];
        line.extend(self.conditions());
        line.push(action.into());
        for value in values {
            line.push(field(&self.with_captures(value, false)?));
        }
        out.header_rewrite.push(line.join(" "));
        Ok(())
    }

    fn jq(&self, out: &mut LoonRewrite, name: &str, expression: String) -> Result<(), Failure> {
        self.phase_of(name)?;
        let mut line = vec![format!("{}-jq", self.phase()), field(&self.url)];
        line.extend(self.conditions());
        line.push(expression);
        out.body_rewrite.push(line.join(" "));
        Ok(())
    }

    /// A Loon value as the JSON literal jq reads.
    fn json(&self, arg: &Arg) -> Result<String, Failure> {
        match arg {
            Arg::Token(t) if t.kind == Kind::Str => Ok(json_string(&self.with_captures(t.text.clone(), false)?)),
            Arg::Token(t) if matches!(t.kind, Kind::Number | Kind::Json | Kind::Word) => Ok(t.text.clone()),
            _ => Err(Unreadable),
        }
    }

    fn with(&mut self, out: &mut LoonRewrite) -> Result<(), Failure> {
        if !self.reader.take_word("with") || out.scripts.len() != 1 {
            return Err(Unreadable);
        }
        let mut options: Vec<(String, String)> = Vec::new();
        loop {
            let key = self.reader.next()?;
            self.reader.expect_symbol("=")?;
            let value = self.reader.next()?;
            if key.kind != Kind::Word || value.kind == Kind::Symbol {
                return Err(Unreadable);
            }
            options.retain(|(k, _)| *k != key.text);
            options.push((key.text, value.text));
            if !self.reader.take_symbol(",") {
                break;
            }
        }
        if !self.reader.done() {
            return Err(Unreadable);
        }
        let option = |key: &str| options.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        let script = &mut out.scripts[0];
        script.tag = option("tag").unwrap_or_default();
        for (key, name) in [
            ("requires-body", "requires_body"),
            ("binary-body-mode", "binary_body_mode"),
            ("timeout", "timeout"),
            ("enable", "enable"),
        ] {
            if let Some(value) = option(name) {
                script.fields.push((key, value));
            }
        }
        Ok(())
    }
}

/// Branches that any may pass, as one test: all on the URL, or all on the
/// same head, since the Core asks the URL and each head apart.
fn alternation(branches: &[Vec<Test>]) -> Result<Test, Failure> {
    let tests: Vec<&Test> = branches.iter().flatten().collect();
    if tests.iter().any(|t| t.capture.is_some()) {
        return Err(Unsupported);
    }
    if tests.iter().all(|t| t.subject == "url") {
        let regex = branches
            .iter()
            .map(|b| format!("(?:{})", all_urls(&b.iter().collect::<Vec<_>>())))
            .collect::<Vec<_>>()
            .join("|");
        return Ok(Test { subject: "url".into(), regex, ..Default::default() });
    }
    let on_response = tests[0].on_response;
    if tests.iter().any(|t| t.subject == "url" || t.on_response != on_response) {
        return Err(Unsupported);
    }
    let alternatives = branches.iter().map(|b| b.iter().map(lookahead).collect::<String>()).collect::<Vec<_>>().join("|");
    Ok(Test {
        subject: HEAD.into(),
        lookahead: Some(format!("(?:{alternatives})")),
        on_response,
        ..Default::default()
    })
}

fn all_urls(tests: &[&Test]) -> String {
    if tests.len() == 1 {
        return tests[0].regex.clone();
    }
    format!("^{}", tests.iter().map(|t| format!(r"(?=[\s\S]*?(?:{}))", t.regex)).collect::<String>())
}

/// A test on the method, the status or a header as a lookahead over a head,
/// whose first line starts with the method and whose header lines run
/// `\r\nName: value`.
fn lookahead(test: &Test) -> String {
    if let Some(lookahead) = &test.lookahead {
        return lookahead.clone();
    }
    let value = match &test.exact {
        Some(exact) => escape(exact),
        None => test.within.clone().unwrap_or_default(),
    };
    match test.subject.as_str() {
        "method" => format!("(?={value} )"),
        STATUS => format!(r"(?=\S+ {value}(?: |\r\n))"),
        name => format!(r"(?=[\s\S]*\r\n(?i:{}): {value}\r\n)", escape(name)),
    }
}

/// A regex Loon finds in a value as a match of the whole value, `filler`
/// standing for the rest of it on a side the regex does not anchor.
fn within(regex: &str, flags: &str, filler: &str) -> String {
    let start = regex.starts_with('^') && !regex.contains('|');
    let end = regex.ends_with('$') && !regex.ends_with(r"\$") && !regex.contains('|');
    let from = usize::from(start);
    let to = regex.len().saturating_sub(usize::from(end)).max(from);
    let inner = &regex[from..to];
    format!(
        "{}(?:{}){}",
        if start { "" } else { filler },
        scoped(inner, flags),
        if end { "" } else { filler }
    )
}

fn scoped(regex: &str, flags: &str) -> String {
    if flags.is_empty() { regex.into() } else { format!("(?{flags}:{regex})") }
}

fn text(arg: &Arg) -> Result<String, Failure> {
    match arg {
        Arg::Token(t) if t.kind == Kind::Str => Ok(t.text.clone()),
        _ => Err(Unreadable),
    }
}

fn status(arg: &Arg) -> Result<u16, Failure> {
    match arg {
        Arg::Token(t) if t.kind == Kind::Number => {
            t.text.parse::<u16>().ok().filter(|s| (100..=599).contains(s)).ok_or(Unreadable)
        }
        _ => Err(Unreadable),
    }
}

fn regex(arg: &Arg) -> Result<String, Failure> {
    match arg {
        Arg::Token(t) if t.kind == Kind::Regex => Ok(scoped(&t.text, &t.flags)),
        _ => Err(Unreadable),
    }
}

fn boolean(arg: &Arg) -> Result<bool, Failure> {
    match arg {
        Arg::Token(t) if t.is_word("true") => Ok(true),
        Arg::Token(t) if t.is_word("false") => Ok(false),
        _ => Err(Unreadable),
    }
}

fn argument_text(arg: &Arg) -> Result<String, Failure> {
    match arg {
        Arg::Token(t) if t.kind == Kind::Str => Ok(t.text.clone()),
        Arg::Token(t) if t.kind == Kind::Json => Err(Unsupported),
        _ => Err(Unreadable),
    }
}

fn mock_data(name: &str, args: &[Arg], base64_at: usize) -> Result<Vec<(String, String)>, Failure> {
    let base64 = args.len() > base64_at && boolean(&args[base64_at])?;
    let kind = if name.ends_with("_file") {
        "file"
    } else if base64 {
        "base64"
    } else {
        "text"
    };
    Ok(vec![("data-type".into(), kind.into()), ("data".into(), text(&args[1])?)])
}

fn content_type_of(args: &[Arg]) -> Result<Option<(String, String)>, Failure> {
    let name = text(&args[0])?.to_lowercase();
    Ok(content_type(&name).map(|t| ("header".into(), format!("Content-Type:{t}"))))
}

/// jsonEditJq: Stash's edits leave null and false be, but add writes over
/// null; Loon's paths to delete name the body as it came, as
/// `data[0] data[1]` means.
pub(super) fn json_edit_jq(edit: &str, args: &[String], stash: bool) -> Option<String> {
    let delete = edit == "del";
    if args.is_empty() || (!delete && args.len() % 2 == 1) {
        return None;
    }
    if delete && !stash {
        let paths: Result<Vec<_>, _> = args.iter().map(|a| path(a)).collect();
        return Some(format!("del({})", paths.ok()?.join(", ")));
    }
    let step = if delete { 1 } else { 2 };
    let mut edits = Vec::new();
    for i in (0..args.len()).step_by(step) {
        let value = if delete { None } else { Some(literal(&args[i + 1])) };
        edits.push(json_edit(edit, &path(&args[i]).ok()?, value.as_deref(), stash).ok()?);
    }
    Some(edits.join(" | "))
}

fn json_edit(edit: &str, path: &str, value: Option<&str>, stash: bool) -> Result<String, Failure> {
    const PRESENT: &str = ". != null and . != false";
    let value = value.unwrap_or_default();
    Ok(match (edit, stash) {
        ("add", false) => format!("{path} = {value}"),
        ("add", true) => format!("if {path} == null then {path} = {value} else . end"),
        ("replace", false) => format!("if {path} != null then {path} = {value} else . end"),
        ("replace", true) => format!("if ({path} | {PRESENT}) then {path} = {value} else . end"),
        ("del", false) => format!("del({path})"),
        ("del", true) => format!("if ({path} | {PRESENT}) then del({path}) else . end"),
        _ => return Err(Unreadable),
    })
}

/// Loon writes a space in a quoted value as `\x20`, which JSON lacks.
fn literal(text: &str) -> String {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
        return value.to_string();
    }
    let first = text.chars().next();
    let quoted = text.len() > 1 && matches!(first, Some('"' | '\'')) && text.ends_with(first.unwrap());
    if !quoted {
        return json_string(text);
    }
    let q = first.unwrap();
    static HEX: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\\x([0-9A-Fa-f]{2})").unwrap());
    let inner = &text[1..text.len() - 1];
    let inner = HEX.replace_all(inner, |c: &regex::Captures| {
        char::from_u32(u32::from_str_radix(&c[1], 16).unwrap_or(0)).map(String::from).unwrap_or_default()
    });
    json_string(&inner.replace(&format!("\\{q}"), &q.to_string()))
}

/// jsonEditArgs: the arguments of a JSON edit, split on the spaces outside
/// quotes, objects and arrays.
pub(super) fn json_edit_args(text: &str) -> Option<Vec<String>> {
    let mut args = Vec::new();
    let mut current = String::new();
    let (mut depth, mut quoted) = (0i32, false);
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if quoted {
            current.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            } else if c == '"' {
                quoted = false;
            }
            continue;
        }
        if matches!(c, ' ' | '\t') && depth == 0 {
            if !current.is_empty() {
                args.push(std::mem::take(&mut current));
            }
            continue;
        }
        current.push(c);
        match c {
            '"' => quoted = true,
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            _ => {}
        }
    }
    if quoted || depth != 0 {
        return None;
    }
    if !current.is_empty() {
        args.push(current);
    }
    Some(args)
}

/// A Loon JSON path, dotted with `[n]` for array items, as jq's.
fn path(path: &str) -> Result<String, Failure> {
    static SEGMENT: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^([^\[\]]*)((?:\[[0-9]+\])*)$").unwrap());
    static PLAIN: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").unwrap());
    let mut out = String::new();
    for segment in path.split('.') {
        let m = SEGMENT.captures(segment).ok_or(Unreadable)?;
        let key = &m[1];
        if !key.is_empty() {
            if PLAIN.is_match(key) {
                out.push('.');
                out.push_str(key);
            } else {
                out.push('.');
                out.push_str(&json_string(key));
            }
        }
        out.push_str(&m[2]);
    }
    Ok(if out.is_empty() {
        ".".into()
    } else if out.starts_with('.') {
        out
    } else {
        format!(".{out}")
    })
}
