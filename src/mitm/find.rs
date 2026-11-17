//! Read-only FindController adapter. ECMAScript regex matches the Dart source;
//! native selection offsets are UTF-8 bytes, not its UTF-16 or scalar offsets.
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc,
};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub query: String,
    pub case_sensitive: bool,
    pub regex: bool,
    pub whole_word: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    Cancelled,
    Timeout,
    Runtime,
}

const FIND: &str = r#"(text, pattern, sensitive) => {
    let re;
    try { re = new RegExp(pattern, sensitive ? 'gm' : 'gmi'); }
    catch (_) { return {buffer:new ArrayBuffer(0), length:0}; }
    let ranges = new Uint32Array(1024), size = 0, match;
    while ((match = re.exec(text)) !== null) {
        if (size + 2 > ranges.length) {
            const bigger = new Uint32Array(ranges.length * 2);
            bigger.set(ranges); ranges = bigger;
        }
        ranges[size++] = match.index;
        ranges[size++] = match.index + match[0].length;
        if (match[0].length === 0) re.lastIndex++;
    }
    return {buffer:ranges.buffer, length:size};
}"#;

pub fn search(
    text: &str,
    options: &Options,
    generation: Arc<AtomicU64>,
    expected: u64,
    timeout: Duration,
) -> Result<Vec<[u32; 2]>, Error> {
    if options.query.is_empty() {
        return Ok(Vec::new());
    }
    if text.len() > i32::MAX as usize {
        return Err(Error::Runtime);
    }
    let pattern = if options.regex {
        options.query.clone()
    } else {
        let mut escaped = String::new();
        for ch in options.query.chars() {
            if r"\^$.|?*+()[]{}".contains(ch) {
                escaped.push('\\');
            }
            escaped.push(ch);
        }
        escaped
    };
    let pattern = if options.whole_word {
        format!("\\b{pattern}\\b")
    } else {
        pattern
    };
    let deadline = Instant::now() + timeout;
    let result = (|| -> rquickjs::Result<Vec<u32>> {
        let runtime = rquickjs::Runtime::new()?;
        runtime.set_memory_limit(256 * 1024 * 1024);
        let cancel = generation.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            cancel.load(Ordering::Relaxed) != expected || Instant::now() >= deadline
        })));
        let context = rquickjs::Context::full(&runtime)?;
        context.with(|ctx| {
            let function: rquickjs::Function = ctx.eval(FIND)?;
            let found: rquickjs::Object = function.call((text, pattern, options.case_sensitive))?;
            let count: usize = found.get("length")?;
            let buffer: rquickjs::ArrayBuffer = found.get("buffer")?;
            let bytes = buffer.as_bytes().ok_or(rquickjs::Error::Unknown)?;
            Ok(bytes
                .chunks_exact(4)
                .take(count)
                .map(|b| u32::from_ne_bytes(b.try_into().unwrap()))
                .collect())
        })
    })();
    if generation.load(Ordering::Relaxed) != expected {
        return Err(Error::Cancelled);
    }
    if Instant::now() >= deadline {
        return Err(Error::Timeout);
    }
    let offsets = result.map_err(|_| Error::Runtime)?;
    let mut chars = text.chars();
    let (mut utf16, mut byte) = (0usize, 0usize);
    let mut ranges = Vec::with_capacity(offsets.len() / 2);
    for range in offsets.chunks_exact(2) {
        let mut positions = [0; 2];
        for (position, target) in positions.iter_mut().zip(range) {
            while utf16 < *target as usize {
                let Some(ch) = chars.next() else {
                    break;
                };
                utf16 += ch.len_utf16();
                byte += ch.len_utf8();
            }
            *position = byte as u32;
        }
        ranges.push(positions);
    }
    Ok(ranges)
}

type Completed = (u64, Result<Vec<[u32; 2]>, Error>);
#[derive(Default)]
pub struct Finder {
    generation: Arc<AtomicU64>,
    queued: Option<(u64, Arc<str>, Options)>,
    running: Option<(u64, mpsc::Receiver<Completed>)>,
    pub matches: Vec<[u32; 2]>,
    pub current: Option<usize>,
    pub busy: bool,
    pub error: Option<Error>,
    caret: u32,
}
impl Finder {
    pub fn active(&self) -> bool {
        self.running.is_some() || self.queued.is_some()
    }
    pub fn submit(&mut self, text: Arc<str>, options: Options) {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.queued = None;
        self.matches.clear();
        self.current = None;
        self.error = None;
        self.busy = !options.query.is_empty();
        if self.busy {
            self.queued = Some((generation, text, options));
        }
        self.start();
    }
    pub fn reset(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.queued = None;
        self.matches.clear();
        self.current = None;
        self.error = None;
        self.busy = false;
        self.caret = 0;
    }
    pub fn close(&mut self) {
        let caret = self.caret;
        self.reset();
        self.caret = caret;
    }
    fn start(&mut self) {
        if self.running.is_some() {
            return;
        }
        if let Some((id, text, options)) = self.queued.take() {
            let (tx, rx) = mpsc::sync_channel(1);
            let generation = self.generation.clone();
            std::thread::spawn(move || {
                let result = search(&text, &options, generation, id, Duration::from_secs(5));
                let _ = tx.send((id, result));
            });
            self.running = Some((id, rx));
        }
    }
    pub fn tick(&mut self) -> bool {
        let done = self
            .running
            .as_ref()
            .and_then(|(id, rx)| match rx.try_recv() {
                Ok(done) => Some(done),
                Err(mpsc::TryRecvError::Disconnected) => Some((*id, Err(Error::Runtime))),
                _ => None,
            });
        let mut changed = false;
        if let Some((id, result)) = done {
            self.running = None;
            if id == self.generation.load(Ordering::Relaxed) {
                self.busy = false;
                match result {
                    Ok(matches) => {
                        self.matches = matches;
                        self.current = (!self.matches.is_empty()).then(|| {
                            self.matches
                                .iter()
                                .position(|m| m[0] >= self.caret)
                                .unwrap_or(0)
                        });
                        self.remember();
                    }
                    Err(error) => self.error = Some(error),
                }
                changed = true;
            }
        }
        self.start();
        changed
    }
    pub fn navigate(&mut self, previous: bool) {
        let count = self.matches.len();
        if count == 0 {
            return;
        }
        let current = self.current.unwrap_or(0);
        self.current = Some(if previous {
            (current + count - 1) % count
        } else {
            (current + 1) % count
        });
        self.remember();
    }
    fn remember(&mut self) {
        if let Some(index) = self.current {
            self.caret = self.matches[index][0];
        }
    }
    pub fn selection(&self) -> Option<[u32; 2]> {
        self.current.and_then(|i| self.matches.get(i).copied())
    }
}
impl Drop for Finder {
    fn drop(&mut self) {
        self.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn find(
        text: &str,
        query: &str,
        case_sensitive: bool,
        regex: bool,
        whole_word: bool,
    ) -> Vec<[u32; 2]> {
        search(
            text,
            &Options {
                query: query.into(),
                case_sensitive,
                regex,
                whole_word,
            },
            Arc::new(AtomicU64::new(1)),
            1,
            Duration::from_secs(2),
        )
        .unwrap()
    }
    #[test]
    fn upstream_case_whole_word_regex_and_invalid_patterns_are_preserved() {
        let text="proxies:\n  - name: Port-A\n    port: 80\n    port: 8080\n    sport: 1\n  - DST-PORT,80,DIRECT";
        assert_eq!(find(text, "port", false, false, false).len(), 5);
        assert_eq!(find(text, "port", true, false, false).len(), 3);
        assert_eq!(find(text, "port", true, false, true).len(), 2);
        assert_eq!(find(text, r"^    port", false, true, false).len(), 2);
        assert_eq!(find(text, r"(?<=port: )\d+", false, true, false).len(), 3);
        assert!(find(text, "[", false, true, false).is_empty());
        assert_eq!(find("a.b aXb", "a.b", false, false, false), vec![[0, 3]]);
    }
    #[test]
    fn unicode_byte_offsets_and_empty_matches_follow_upstream_utf16_rounding() {
        assert_eq!(
            find("中😀x\n😀", "😀", false, false, false),
            vec![[3, 7], [9, 13]]
        );
        assert_eq!(
            find("a\nb\nc", r"$", false, true, false),
            vec![[1, 1], [3, 3], [5, 5]]
        );
        assert_eq!(find("😀", r".", false, true, false), vec![[0, 4], [4, 4]]);
    }
    #[test]
    fn expensive_regex_is_interruptible_and_cancelled_work_cannot_replace_latest_query() {
        let text = "a".repeat(20000) + "!";
        let result = search(
            &text,
            &Options {
                query: "(a+)+$".into(),
                regex: true,
                ..Default::default()
            },
            Arc::new(AtomicU64::new(1)),
            1,
            Duration::from_millis(10),
        );
        assert_eq!(result, Err(Error::Timeout));
        let mut finder = Finder::default();
        finder.submit(
            text.into(),
            Options {
                query: "(a+)+$".into(),
                regex: true,
                ..Default::default()
            },
        );
        finder.submit(
            "head\ntail tail".into(),
            Options {
                query: "tail".into(),
                ..Default::default()
            },
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        while finder.busy {
            finder.tick();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(finder.matches, vec![[5, 9], [10, 14]]);
        finder.navigate(true);
        assert_eq!(finder.current, Some(1));
        finder.navigate(false);
        assert_eq!(finder.current, Some(0));
        finder.reset();
        assert!(finder.matches.is_empty());
    }

    #[test]
    fn viewer_normalizes_crlf_like_upstream_without_changing_exported_bytes() {
        let exchange:crate::mitm::MitmExchange=serde_json::from_value(serde_json::json!({"id":1,"start":"fixture","response-header":{"Content-Type":["text/plain"]}})).unwrap();
        let original = "a\r\n中\r\nz\r";
        let data = crate::mitm::MitmBody {
            data: crate::mitm::base64::encode(original.as_bytes()),
            ..Default::default()
        };
        let view = crate::mitm::hex::View::new(1, &exchange, &data, true).unwrap();
        assert_eq!(&*view.text, "a\n中\nz\r");
        assert_eq!(find(&view.text, "^中", false, true, false), vec![[2, 5]]);
        assert_eq!(view.base64("1").unwrap(), data.data);
    }
}
