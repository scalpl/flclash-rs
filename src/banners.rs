//! What the app tells in passing: prism_ui v0.9.5 `banner.dart` (BannerHost:
//! levels, queue, stacking, spring and drag) and FlClash
//! `common/dialog.dart` (showBanner, showFailures, the failure details).
//!
//! [`Notices`] is the worker's side, a short numbered list each snapshot
//! carries; [`Host`] is the window's, which decides what shows when. The
//! banners are drawn by `ui/banners.slint`, once in the window and again in
//! each dialog that would cover them.
use crate::{AppWindow, BannerRow, Banners, FailureGroup};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const COPIED: &str = "复制成功";
pub const EXPORTED: &str = "导出成功";

/// enum BannerLevel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Success,
    Warning,
    Error,
}

impl Level {
    pub const ALL: [Self; 4] = [Self::Info, Self::Success, Self::Warning, Self::Error];
    pub fn name(self) -> &'static str {
        ["info", "success", "warning", "error"][self as usize]
    }
    fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Self::Info | Self::Success => 3,
            Self::Warning => 5,
            Self::Error => 6,
        })
    }
}

/// UpdatingMessage: what failed, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub label: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct Notice {
    id: u64,
    at: Instant,
    pub level: Level,
    pub text: String,
    /// What a tap opens.
    pub failures: Vec<Failure>,
    /// showBanner's onTap: the tool action a tap runs, or a page after LINK.
    pub tap: Option<String>,
    /// An action's own error, which the dialog it was asked in shows itself.
    pub answer: bool,
}

/// Leads a tap that opens a page instead of running an action.
pub const LINK: &str = "open-link:";

/// The worker's latest messages. A snapshot the window never took loses
/// none of them, as the next one carries them too.
#[derive(Default)]
pub struct Notices {
    next: u64,
    list: VecDeque<Notice>,
    answered: String,
}

impl Notices {
    const KEPT: usize = 8;

    fn push(&mut self, level: Level, text: String, failures: Vec<Failure>, answer: bool) {
        if text.is_empty() {
            return;
        }
        self.next += 1;
        self.list.push_back(Notice { id: self.next, at: Instant::now(), level, text, failures, tap: None, answer });
        if self.list.len() > Self::KEPT {
            self.list.pop_front();
        }
    }
    pub fn say(&mut self, level: Level, text: impl Into<String>) {
        self.push(level, text.into(), Vec::new(), false);
    }
    pub fn info(&mut self, text: impl Into<String>) {
        self.say(Level::Info, text);
    }
    pub fn success(&mut self, text: impl Into<String>) {
        self.say(Level::Success, text);
    }
    pub fn error(&mut self, text: impl Into<String>) {
        self.say(Level::Error, text);
    }
    pub fn offer(&mut self, level: Level, text: impl Into<String>, action: impl Into<String>) {
        self.say(level, text);
        if let Some(notice) = self.list.back_mut() {
            notice.tap = Some(action.into());
        }
    }
    /// dialogs.showFailures.
    pub fn failures(&mut self, mut failures: Vec<Failure>) {
        match failures.len() {
            0 => {}
            1 => {
                let Failure { label, message } = failures.remove(0);
                self.error(if label.is_empty() { message } else { format!("{label}：{message}") });
            }
            n => self.push(Level::Error, format!("{n} 项失败，点击查看"), failures, false),
        }
    }
    /// The worker's current error: told once, until it clears or changes.
    pub fn answer(&mut self, error: &str) {
        if self.answered != error {
            self.answered = error.to_owned();
            self.push(Level::Error, error.to_owned(), Vec::new(), true);
        }
    }
    /// An error already told some other way.
    pub fn heard(&mut self, error: &str) {
        self.answered = error.to_owned();
    }
    /// A new action: the same error again is news again.
    pub fn asked(&mut self) {
        self.answered.clear();
    }
    pub fn latest(&self) -> Vec<Notice> {
        self.list.iter().cloned().collect()
    }
}

const ACTION_MIN: Duration = Duration::from_secs(6);
const QUEUED_HOLD: Duration = Duration::from_millis(3150);
const MAX_BUFFERED: usize = 8;
const STACKED_MAX: usize = 3;
const EXIT: Duration = Duration::from_millis(170);
const DISMISS_VELOCITY: f32 = 700.0;
const DISMISS_FRACTION: f32 = 0.5;
const PULL_EXTENT: f32 = 40.0;
const PULL_COEFFICIENT: f32 = 0.55;
/// A press that moves less is a tap.
const SLOP: f32 = 6.0;
/// Told while nobody looked: not worth showing any more.
const STALE: Duration = Duration::from_secs(10);

#[derive(Clone, Copy)]
enum Motion {
    Rest(f32),
    /// _dropSpring: mass 1, stiffness 256, damping 27.2.
    Spring { from: f32, to: f32, velocity: f32, start: Duration },
    /// Curves.easeIn to zero.
    Leave { from: f32, start: Duration },
}

impl Motion {
    fn at(self, now: Duration) -> f32 {
        match self {
            Self::Rest(value) => value,
            Self::Spring { from, to, velocity, start } => {
                const DECAY: f32 = 27.2 / 2.0;
                let wave = (256.0 - DECAY * DECAY).sqrt();
                let t = now.saturating_sub(start).as_secs_f32();
                let offset = from - to;
                let turn = (velocity + DECAY * offset) / wave;
                to + (-DECAY * t).exp() * (offset * (wave * t).cos() + turn * (wave * t).sin())
            }
            Self::Leave { from, start } => {
                let t = (now.saturating_sub(start).as_secs_f32() / EXIT.as_secs_f32()).min(1.0);
                from * (1.0 - ease_in(t))
            }
        }
    }
    fn moving(self, now: Duration) -> bool {
        match self {
            Self::Rest(_) => false,
            Self::Spring { start, .. } => now.saturating_sub(start) < Duration::from_millis(600),
            Self::Leave { start, .. } => now.saturating_sub(start) < EXIT,
        }
    }
    fn settled(self, now: Duration) -> Self {
        match self {
            _ if self.moving(now) => self,
            Self::Spring { to, .. } => Self::Rest(to),
            Self::Leave { .. } => Self::Rest(0.0),
            rest => rest,
        }
    }
}

/// Cubic(0.42, 0, 1, 1).
fn ease_in(x: f32) -> f32 {
    let curve = |t: f32, a: f32, b: f32| 3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..16 {
        let mid = (low + high) / 2.0;
        if curve(mid, 0.42, 1.0) < x {
            low = mid;
        } else {
            high = mid;
        }
    }
    curve((low + high) / 2.0, 0.0, 1.0)
}

#[derive(Clone)]
struct Message {
    id: i32,
    text: String,
    level: Level,
    failures: Vec<Failure>,
    tap: Option<String>,
}

impl Message {
    fn taps(&self) -> bool {
        self.tap.is_some() || !self.failures.is_empty()
    }
    fn duration(&self) -> Duration {
        let duration = self.level.duration();
        if self.taps() { duration.max(ACTION_MIN) } else { duration }
    }
    fn repeats(&self, other: &Self) -> bool {
        self.text == other.text && self.level == other.level
    }
}

struct Entry {
    message: Message,
    visible: bool,
    drop: Motion,
    fade: Motion,
    pull: Motion,
    hold: Option<Duration>,
    hide: Option<Duration>,
    held: bool,
}

struct Drag {
    id: i32,
    from: f32,
    base: f32,
    moved: bool,
    last: (Duration, f32),
    velocity: f32,
}

/// BannerHostState and _BannerState, with the time passed in.
#[derive(Default)]
pub struct Host {
    stacked: bool,
    entries: Vec<Entry>,
    buffer: VecDeque<Message>,
    next: i32,
    drag: Option<Drag>,
}

impl Host {
    fn set_stacked(&mut self, stacked: bool, now: Duration) {
        if self.stacked != stacked {
            self.stacked = stacked;
            self.process(now);
        }
    }
    fn dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.moved)
    }
    pub fn show(&mut self, text: &str, level: Level, failures: Vec<Failure>, now: Duration) {
        self.offer(text, level, failures, None, now);
    }
    pub fn offer(&mut self, text: &str, level: Level, failures: Vec<Failure>, tap: Option<String>, now: Duration) {
        if text.is_empty() {
            return;
        }
        self.next += 1;
        let mut message = Message { id: self.next, text: text.into(), level, failures, tap };
        if let Some(i) = self.entries.iter().position(|e| e.visible && e.message.repeats(&message)) {
            message.id = self.entries[i].message.id;
            self.entries[i].message = message;
            self.start_timers(i, now);
            return;
        }
        if self.buffer.iter().any(|b| b.repeats(&message)) {
            return;
        }
        self.buffer.push_back(message);
        while self.buffer.len() > MAX_BUFFERED {
            let at = self.buffer.iter().position(|m| m.level != Level::Error).unwrap_or(0);
            self.buffer.remove(at);
        }
        self.process(now);
    }
    fn start_timers(&mut self, index: usize, now: Duration) {
        let dragging = self.dragging();
        let entry = &mut self.entries[index];
        entry.held = false;
        entry.hold = (!dragging).then_some(now + QUEUED_HOLD);
        entry.hide = (!dragging).then_some(now + entry.message.duration());
    }
    fn process(&mut self, now: Duration) {
        if self.dragging() {
            return;
        }
        let most = if self.stacked { STACKED_MAX } else { 1 };
        while !self.buffer.is_empty() {
            if self.entries.iter().filter(|e| e.visible).count() >= most {
                let oldest = self.entries.iter().rposition(|e| e.visible).unwrap();
                if self.entries[oldest].held && !self.entries[oldest].message.taps() {
                    self.leave(oldest, now);
                    continue;
                }
                return;
            }
            // A lone banner's successor waits until it has risen off.
            if !self.stacked && !self.entries.is_empty() {
                return;
            }
            let at = self.buffer.iter().position(|m| m.level == Level::Error).unwrap_or(0);
            let message = self.buffer.remove(at).unwrap();
            self.entries.insert(
                0,
                Entry {
                    message,
                    visible: true,
                    drop: Motion::Spring { from: 0.0, to: 1.0, velocity: 0.0, start: now },
                    fade: Motion::Rest(1.0),
                    pull: Motion::Rest(0.0),
                    hold: None,
                    hide: None,
                    held: false,
                },
            );
            self.start_timers(0, now);
        }
    }
    fn leave(&mut self, index: usize, now: Duration) {
        let stacked = self.stacked;
        let entry = &mut self.entries[index];
        entry.visible = false;
        (entry.hold, entry.hide, entry.held) = (None, None, false);
        entry.pull = Motion::Rest(entry.pull.at(now));
        entry.drop = Motion::Leave { from: entry.drop.at(now), start: now };
        if stacked {
            entry.fade = Motion::Leave { from: 1.0, start: now };
        }
    }
    pub fn dismiss(&mut self, id: i32, now: Duration) {
        if self.drag.take_if(|d| d.id == id).is_some() {
            self.resume(now);
        }
        if let Some(i) = self.entries.iter().position(|e| e.visible && e.message.id == id) {
            self.leave(i, now);
        }
        self.process(now);
    }
    fn resume(&mut self, now: Duration) {
        for i in 0..self.entries.len() {
            if self.entries[i].visible {
                self.start_timers(i, now);
            }
        }
    }
    pub fn press(&mut self, id: i32, y: f32, now: Duration) {
        if let Some(entry) = self.entries.iter().find(|e| e.visible && e.message.id == id) {
            self.drag = Some(Drag { id, from: y, base: entry.pull.at(now), moved: false, last: (now, y), velocity: 0.0 });
        }
    }
    pub fn pull(&mut self, y: f32, now: Duration) {
        let Some(drag) = &mut self.drag else { return };
        if !drag.moved {
            if (y - drag.from).abs() < SLOP {
                return;
            }
            drag.moved = true;
            for entry in &mut self.entries {
                (entry.hold, entry.hide, entry.held) = (None, None, false);
            }
        }
        let passed = now.saturating_sub(drag.last.0).as_secs_f32();
        if passed > 0.0 {
            drag.velocity = (y - drag.last.1) / passed;
            drag.last = (now, y);
        }
        let pull = drag.base + y - drag.from;
        let id = drag.id;
        if let Some(entry) = self.entries.iter_mut().find(|e| e.message.id == id) {
            entry.pull = Motion::Rest(if pull <= 0.0 { pull } else { PULL_EXTENT * (1.0 - 1.0 / (PULL_COEFFICIENT * pull / PULL_EXTENT + 1.0)) });
        }
    }
    /// `reach` is how far up hides it: its place and its height. Returns
    /// what a tap opens.
    pub fn release(&mut self, reach: f32, now: Duration) -> (Vec<Failure>, Option<String>) {
        let nothing = || (Vec::new(), None);
        let Some(drag) = self.drag.take() else { return nothing() };
        let Some(i) = self.entries.iter().position(|e| e.visible && e.message.id == drag.id) else { return nothing() };
        if !drag.moved {
            let message = &self.entries[i].message;
            let (taps, opens) = (message.taps(), (message.failures.clone(), message.tap.clone()));
            if taps {
                self.dismiss(drag.id, now);
            }
            return opens;
        }
        self.resume(now);
        // Held still before letting go: no fling.
        let velocity = if now.saturating_sub(drag.last.0) > Duration::from_millis(80) { 0.0 } else { drag.velocity };
        let offset = self.entries[i].pull.at(now);
        if velocity <= -DISMISS_VELOCITY || offset <= -reach * DISMISS_FRACTION {
            self.dismiss(drag.id, now);
        } else {
            self.entries[i].pull = Motion::Spring { from: offset, to: 0.0, velocity, start: now };
            self.process(now);
        }
        nothing()
    }
    pub fn tick(&mut self, now: Duration) {
        for i in 0..self.entries.len() {
            let entry = &mut self.entries[i];
            if entry.hold.is_some_and(|at| now >= at) {
                entry.hold = None;
                entry.held = true;
            }
            if entry.hide.is_some_and(|at| now >= at) {
                self.leave(i, now);
            }
            let entry = &mut self.entries[i];
            entry.drop = entry.drop.settled(now);
            entry.fade = entry.fade.settled(now);
            entry.pull = entry.pull.settled(now);
        }
        self.entries.retain(|e| e.visible || e.drop.moving(now));
        self.process(now);
    }
    /// When [`Self::tick`] is next due; zero is the next frame.
    pub fn wake(&self, now: Duration) -> Option<Duration> {
        if self.entries.iter().any(|e| e.drop.moving(now) || e.fade.moving(now) || e.pull.moving(now)) {
            return Some(Duration::ZERO);
        }
        self.entries.iter().flat_map(|e| [e.hold, e.hide]).flatten().min().map(|at| at.saturating_sub(now))
    }
    fn rows(&self, now: Duration) -> Vec<BannerRow> {
        self.entries
            .iter()
            .map(|e| BannerRow {
                id: e.message.id,
                text: e.message.text.as_str().into(),
                level: e.message.level as i32,
                shown: e.visible,
                tap: e.message.taps(),
                drop: e.drop.at(now),
                fade: e.fade.at(now),
                pull: e.pull.at(now),
            })
            .collect()
    }
}

/// _FailureDetailsSheet: the labels that failed the same way, together.
fn groups(failures: &[Failure]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for failure in failures {
        match out.iter_mut().find(|(message, _)| *message == failure.message) {
            Some((_, labels)) => labels.push(failure.label.clone()),
            None => out.push((failure.message.clone(), vec![failure.label.clone()])),
        }
    }
    out
}

struct Shown {
    host: RefCell<Host>,
    rows: Rc<VecModel<BannerRow>>,
    timer: slint::Timer,
    started: Instant,
    /// The last of the worker's notices taken.
    taken: RefCell<u64>,
}

thread_local! {
    static SHOWN: RefCell<Option<Rc<Shown>>> = const { RefCell::new(None) };
}

impl Shown {
    fn refresh(self: &Rc<Self>) {
        let now = self.started.elapsed();
        let (rows, wake) = {
            let mut host = self.host.borrow_mut();
            host.tick(now);
            (host.rows(now), host.wake(now))
        };
        // The rows keep their places, so a press on one lasts.
        let same = self.rows.row_count() == rows.len() && self.rows.iter().zip(&rows).all(|(a, b)| a.id == b.id);
        if same {
            for (i, row) in rows.into_iter().enumerate() {
                if self.rows.row_data(i).as_ref() != Some(&row) {
                    self.rows.set_row_data(i, row);
                }
            }
        } else {
            self.rows.set_vec(rows);
        }
        match wake {
            Some(after) => {
                let this = Rc::downgrade(self);
                self.timer.start(slint::TimerMode::SingleShot, after.max(Duration::from_millis(16)), move || {
                    if let Some(this) = this.upgrade() {
                        this.refresh();
                    }
                });
            }
            None => self.timer.stop(),
        }
    }
    fn change(self: &Rc<Self>, change: impl FnOnce(&mut Host, Duration)) {
        change(&mut self.host.borrow_mut(), self.started.elapsed());
        self.refresh();
    }
}

fn shown() -> Option<Rc<Shown>> {
    SHOWN.with_borrow(Clone::clone)
}

pub fn install(window: &AppWindow) {
    let this = Rc::new(Shown {
        host: RefCell::new(Host { stacked: true, ..Default::default() }),
        rows: Rc::default(),
        timer: slint::Timer::default(),
        started: Instant::now(),
        taken: RefCell::new(0),
    });
    let ui = window.global::<Banners>();
    ui.set_rows(ModelRc::from(this.rows.clone()));
    ui.on_stacked_changed(|stacked| {
        if let Some(s) = shown() {
            s.change(|host, now| host.set_stacked(stacked, now));
        }
    });
    ui.on_press(|id, y| {
        if let Some(s) = shown() {
            s.change(|host, now| host.press(id, y, now));
        }
    });
    ui.on_moved(|y| {
        if let Some(s) = shown() {
            s.change(|host, now| host.pull(y, now));
        }
    });
    let weak = window.as_weak();
    ui.on_release(move |reach| {
        let (Some(s), Some(window)) = (shown(), weak.upgrade()) else { return };
        let (mut failures, mut tap) = (Vec::new(), None);
        s.change(|host, now| (failures, tap) = host.release(reach, now));
        if let Some(action) = tap {
            // dialogs.openUrl.
            if let Some(url) = action.strip_prefix(LINK) {
                if let Err(error) = crate::app_update::open(url) {
                    show(&error.to_string(), Level::Error);
                }
                return;
            }
            window.invoke_tool_action(action.into(), "".into(), "".into(), "".into(), "".into());
        }
        if failures.is_empty() {
            return;
        }
        let groups: Vec<_> = groups(&failures)
            .into_iter()
            .map(|(message, labels)| FailureGroup {
                message: message.into(),
                labels: ModelRc::new(VecModel::from(labels.into_iter().map(SharedString::from).collect::<Vec<_>>())),
            })
            .collect();
        window.global::<Banners>().set_failures(ModelRc::new(VecModel::from(groups)));
        window.invoke_open_failure_details();
    });
    SHOWN.with_borrow_mut(|s| *s = Some(this));
}

/// dialogs.showBanner, from the window's own code.
pub fn show(text: &str, level: Level) {
    if let Some(s) = shown() {
        s.change(|host, now| host.show(text, level, Vec::new(), now));
    }
}

/// dialogs.copy.
pub fn copy(text: &str, level: Level) {
    match crate::platform::copy_text(text) {
        Ok(()) => show(COPIED, level),
        Err(error) => show(&error.to_string(), Level::Error),
    }
}

/// What the worker told since the last snapshot taken. `answered` is
/// whether an open dialog shows the action's error itself.
pub fn accept(notices: &[Notice], answered: impl Fn() -> bool) {
    let Some(s) = shown() else { return };
    let last = *s.taken.borrow();
    for notice in notices.iter().filter(|n| n.id > last) {
        *s.taken.borrow_mut() = notice.id;
        if notice.at.elapsed() > STALE || (notice.answer && answered()) {
            continue;
        }
        s.change(|host, now| host.offer(&notice.text, notice.level, notice.failures.clone(), notice.tap.clone(), now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }
    fn texts(host: &Host) -> Vec<(&str, bool)> {
        host.entries.iter().map(|e| (e.message.text.as_str(), e.visible)).collect()
    }
    /// Ticks as the window would, up to `to`.
    fn run(host: &mut Host, from: u64, to: u64) {
        for t in (from..=to).step_by(10) {
            host.tick(ms(t));
        }
    }

    #[test]
    fn three_stack_and_the_oldest_gives_way() {
        let mut host = Host { stacked: true, ..Default::default() };
        for text in ["a", "b", "c"] {
            host.show(text, Level::Error, Vec::new(), ms(0));
        }
        host.show("d", Level::Info, Vec::new(), ms(0));
        assert_eq!(texts(&host), [("c", true), ("b", true), ("a", true)]);
        // Shown for the hold, the oldest leaves for the one waiting.
        run(&mut host, 0, 3140);
        assert_eq!(texts(&host).len(), 3);
        run(&mut host, 3150, 3150);
        assert_eq!(texts(&host), [("d", true), ("c", true), ("b", true), ("a", false)]);
        run(&mut host, 3160, 3400);
        assert_eq!(texts(&host), [("d", true), ("c", true), ("b", true)]);
        // Errors stay six seconds, information three.
        run(&mut host, 3410, 6500);
        assert_eq!(texts(&host), []);
        assert_eq!(host.wake(ms(6500)), None);
    }

    #[test]
    fn a_lone_banner_waits_for_the_one_before_and_errors_go_first() {
        let mut host = Host::default();
        host.show("a", Level::Info, Vec::new(), ms(0));
        host.show("b", Level::Info, Vec::new(), ms(0));
        host.show("bad", Level::Error, Vec::new(), ms(0));
        host.show("b", Level::Info, Vec::new(), ms(0));
        assert_eq!(texts(&host), [("a", true)]);
        assert_eq!(host.buffer.len(), 2);
        run(&mut host, 0, 3000);
        assert_eq!(texts(&host), [("a", false)]);
        run(&mut host, 3010, 3200);
        assert_eq!(texts(&host), [("bad", true)]);
    }

    #[test]
    fn a_repeat_shows_longer_instead_of_twice() {
        let mut host = Host { stacked: true, ..Default::default() };
        host.show("a", Level::Success, Vec::new(), ms(0));
        run(&mut host, 0, 2500);
        host.show("a", Level::Success, Vec::new(), ms(2500));
        host.show("a", Level::Info, Vec::new(), ms(2500));
        assert_eq!(texts(&host), [("a", true), ("a", true)]);
        run(&mut host, 2500, 5400);
        assert_eq!(texts(&host).len(), 2);
        run(&mut host, 5410, 5800);
        assert_eq!(texts(&host), []);
    }

    #[test]
    fn a_drag_holds_it_and_up_dismisses() {
        let mut host = Host { stacked: true, ..Default::default() };
        host.show("a", Level::Info, Vec::new(), ms(0));
        run(&mut host, 0, 1000);
        let id = host.entries[0].message.id;
        host.press(id, 80.0, ms(1000));
        host.pull(100.0, ms(1050));
        // Down, it resists; and no timer runs.
        let pull = host.entries[0].pull.at(ms(1050));
        assert!(pull > 5.0 && pull < 11.0, "{pull}");
        run(&mut host, 1060, 9000);
        assert_eq!(texts(&host), [("a", true)]);
        assert!(host.release(111.0, ms(9000)).0.is_empty());
        run(&mut host, 9000, 9700);
        assert_eq!(host.entries[0].pull.at(ms(9700)), 0.0);
        // Past half its way, it goes.
        host.press(id, 80.0, ms(9700));
        host.pull(20.0, ms(9900));
        host.release(111.0, ms(10000));
        assert_eq!(texts(&host), [("a", false)]);
    }

    #[test]
    fn several_failures_are_one_banner_with_details() {
        let failure = |label: &str, message: &str| Failure { label: label.into(), message: message.into() };
        let mut notices = Notices::default();
        notices.failures(vec![failure("一", "超时")]);
        let all = vec![failure("一", "超时"), failure("二", "证书错误"), failure("三", "超时")];
        notices.failures(all.clone());
        let latest = notices.latest();
        assert_eq!(latest[0].text, "一：超时");
        assert_eq!(latest[1].text, "3 项失败，点击查看");
        assert_eq!(groups(&all), [("超时".into(), vec!["一".into(), "三".into()]), ("证书错误".into(), vec!["二".into()])]);
        let mut host = Host { stacked: true, ..Default::default() };
        host.show(&latest[1].text, Level::Error, latest[1].failures.clone(), ms(0));
        let id = host.entries[0].message.id;
        host.press(id, 80.0, ms(500));
        assert_eq!(host.release(111.0, ms(550)), (all, None));
    }

    #[test]
    fn a_banner_may_offer_an_action() {
        let mut notices = Notices::default();
        notices.offer(Level::Success, "更新已下载，点击安装", "update-install");
        let notice = notices.latest().pop().unwrap();
        let mut host = Host { stacked: true, ..Default::default() };
        host.offer(&notice.text, notice.level, notice.failures.clone(), notice.tap.clone(), ms(0));
        run(&mut host, 0, 500);
        assert!(host.rows(ms(500))[0].tap);
        host.press(1, 10.0, ms(500));
        assert_eq!(host.release(111.0, ms(550)).1, Some("update-install".to_string()));
        run(&mut host, 550, 900);
        assert!(host.entries.iter().all(|e| !e.visible), "a tap takes it away");
    }

    #[test]
    fn an_error_is_told_once_until_asked_again() {
        let mut notices = Notices::default();
        for error in ["坏了", "坏了", "", "坏了"] {
            notices.answer(error);
        }
        assert_eq!(notices.latest().len(), 2);
        notices.asked();
        notices.answer("坏了");
        assert_eq!(notices.latest().len(), 3);
        notices.asked();
        notices.heard("坏了");
        notices.answer("坏了");
        assert_eq!(notices.latest().len(), 3);
        for n in 0..20 {
            notices.info(n.to_string());
        }
        assert_eq!(notices.latest().len(), Notices::KEPT);
    }
}
