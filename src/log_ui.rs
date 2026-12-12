//! Native list adapter; parsing/search rules live in logs.rs, I/O in worker.rs.
//!
//! logs.dart lays the feed on a reversed axis: the newest record is on top
//! and following keeps the list at the top. While the reader is away from the
//! top the shown rows stay put (as the requests page does), so records
//! arriving above never move what is being read.
use crate::{
    logs::{self, Entry, View},
    worker::Command,
    AppWindow, LogDisplay, RequestChip,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc, sync::mpsc::SyncSender};
#[derive(Default)]
pub struct Controller {
    state: View,
    scroll_settle: slint::Timer,
    reset_seen: u64,
    clear_pending: bool,
    bar_idle: slint::Timer,
    hint_idle: slint::Timer,
}
pub fn install(w: &AppWindow, commands: SyncSender<Command>) -> Rc<RefCell<Controller>> {
    let controller = Rc::new(RefCell::new(Controller::default()));
    let weak = w.as_weak();
    let ctl = controller.clone();
    let timer_controller = Rc::downgrade(&controller);
    let scrub_controller = controller.clone();
    let scrub_owner = Rc::downgrade(&controller);
    let scrub_window = w.as_weak();
    w.on_log_scrub(move |kind, delta| {
        let Some(w) = scrub_window.upgrade() else {
            return;
        };
        if w.get_page() != 5 {
            return;
        }
        let mut ctl = scrub_controller.borrow_mut();
        if kind == "start" {
            w.set_log_bar_held(true);
            w.set_log_seek_end(false);
            ctl.hint_idle.stop();
            w.set_log_hint_visible(true);
            ctl.start_scroll(&w, scrub_owner.clone());
        } else if kind == "move" {
            let target = (w.get_log_scroll_y() + delta).clamp(w.get_log_end_y(), 0.0);
            w.set_log_seek_end(at_end(target));
            w.set_log_scroll_y(target);
            ctl.start_scroll(&w, scrub_owner.clone());
        } else if kind == "end" {
            w.set_log_bar_held(false);
            ctl.start_scroll(&w, scrub_owner.clone());
            let weak = w.as_weak();
            ctl.hint_idle.start(
                slint::TimerMode::SingleShot,
                std::time::Duration::from_millis(500),
                move || {
                    if let Some(w) = weak.upgrade() {
                        if !w.get_log_bar_held() {
                            w.set_log_hint_visible(false);
                        }
                    }
                },
            );
        }
        ctl.show_bar(&w);
        ctl.refresh_hint(&w);
    });
    let wheel_controller = controller.clone();
    let wheel_owner = Rc::downgrade(&controller);
    let wheel_window = w.as_weak();
    w.on_log_wheel(move |delta| {
        let Some(w) = wheel_window.upgrade() else {
            return;
        };
        let target = (w.get_log_scroll_y() + delta).clamp(w.get_log_end_y(), 0.0);
        let mut ctl = wheel_controller.borrow_mut();
        w.set_log_seek_end(delta > 0.0 && at_end(target));
        ctl.start_scroll(&w, wheel_owner.clone());
        w.set_log_scroll_y(target);
    });
    w.on_log_event(move |kind, value| {
        let Some(w) = weak.upgrade() else { return };
        if kind == "export" {
            match crate::platform::choose_log_export() {
                Ok(Some(path)) => {
                    if let Err(error) =
                        commands.try_send(Command::Tool("export-logs".into(), vec![path]))
                    {
                        w.set_error_message(format!("导出暂不可用，请稍后重试：{error}").into());
                    }
                }
                Ok(None) => {}
                Err(error) => w.set_error_message(error.to_string().into()),
            }
            return;
        }
        let mut ctl = ctl.borrow_mut();
        match kind.as_str() {
            "bar-activity" => {
                if w.get_log_bar_held() && w.get_log_end_y() >= 0.0 {
                    w.set_log_bar_held(false);
                    ctl.start_scroll(&w, timer_controller.clone());
                }
                ctl.show_bar(&w);
                ctl.refresh_hint(&w);
                return;
            }
            "clear" => {
                ctl.dismiss_bar(&w);
                ctl.scroll_settle.stop();
                w.set_log_scroll_active(false);
                w.set_log_seek_end(false);
                ctl.clear_pending = true;
                ctl.state.clear();
                w.set_log_scroll_y(0.0);
            }
            "user-scroll" | "scroll-position" => {
                if kind == "user-scroll" {
                    w.set_log_seek_end(at_end(w.get_log_scroll_y()));
                }
                ctl.start_scroll(&w, timer_controller.clone());
                return;
            }
            "search" => ctl.state.query = value.into(),
            "toggle-level" => ctl.state.toggle(&value),
            "add-level" => {
                if logs::LEVELS.contains(&value.as_str()) {
                    ctl.state.levels.insert(value.into());
                }
            }
            "reset" => {
                ctl.state.query.clear();
                ctl.state.levels.clear();
                w.set_log_query("".into());
            }
            "copy" => {
                if let Some(e) = ctl
                    .state
                    .entries
                    .iter()
                    .find(|e| e.id.to_string() == value.as_str())
                {
                    if let Err(error) = crate::platform::copy_text(&e.payload) {
                        w.set_error_message(error.to_string().into());
                    }
                }
                return;
            }
            _ => return,
        }
        ctl.render(&w);
    });
    controller
}
/// The newest record's end of the reversed list: its top.
fn at_end(scroll_y: f32) -> bool {
    scroll_y >= -1.0
}
impl Controller {
    fn refresh_hint(&self, w: &AppWindow) {
        if !w.get_log_hint_visible() {
            return;
        }
        let rows = w.get_log_rows();
        let fraction = if w.get_log_end_y() < 0.0 {
            w.get_log_scroll_y() / w.get_log_end_y()
        } else {
            0.0
        };
        let label = logs::hint_index(rows.row_count(), fraction)
            .and_then(|i| rows.row_data(i))
            .map(|row| row.time)
            .unwrap_or_default();
        w.set_log_hint(label);
    }
    fn show_bar(&mut self, w: &AppWindow) {
        if w.get_log_end_y() >= 0.0 || w.get_log_rows().row_count() == 0 {
            self.dismiss_bar(w);
            return;
        }
        w.set_log_bar_visible(true);
        let weak = w.as_weak();
        self.bar_idle.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(1200),
            move || {
                if let Some(w) = weak.upgrade() {
                    if !w.get_log_bar_held() && !w.get_log_bar_hovered() {
                        w.set_log_bar_visible(false);
                    }
                }
            },
        );
    }
    fn dismiss_bar(&self, w: &AppWindow) {
        self.bar_idle.stop();
        self.hint_idle.stop();
        w.set_log_bar_held(false);
        w.set_log_bar_hovered(false);
        w.set_log_bar_visible(false);
        w.set_log_hint_visible(false);
        w.set_log_hint("".into());
    }
    fn start_scroll(&mut self, w: &AppWindow, owner: std::rc::Weak<RefCell<Controller>>) {
        self.state.following = false;
        w.set_log_following(false);
        w.set_log_scroll_active(true);
        if w.get_log_bar_held() {
            self.scroll_settle.stop();
            return;
        }
        let weak = w.as_weak();
        // Treat a settled native scrollbar or wheel position like upstream's
        // ScrollEndNotification. The timer is idle between user gestures.
        self.scroll_settle.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(200),
            move || {
                let (Some(w), Some(owner)) = (weak.upgrade(), owner.upgrade()) else {
                    return;
                };
                w.set_log_scroll_active(false);
                w.set_log_seek_end(false);
                if w.get_page() == 5 && at_end(w.get_log_scroll_y()) {
                    let mut ctl = owner.borrow_mut();
                    if !ctl.state.following {
                        ctl.state.resume();
                        ctl.render(&w);
                    }
                }
            },
        );
    }
    pub fn navigate(&mut self, w: &AppWindow, page: i32) {
        self.dismiss_bar(w);
        self.scroll_settle.stop();
        w.set_log_seek_end(false);
        w.set_log_scroll_active(false);
        self.state = View::default();
        self.clear_pending = false;
        if page != 5 {
            w.set_log_rows(ModelRc::default());
        }
        if page == 5 {
            self.state.query.clear();
            self.state.levels.clear();
            w.set_log_query("".into());
            w.set_log_search_open(false);
            w.set_log_scroll_y(0.0);
            self.render(w);
        }
    }
    pub fn accept(&mut self, w: &AppWindow, entries: Vec<Entry>) {
        if w.get_page() != 5 {
            return;
        }
        if self.state.accept(entries) {
            // Paused: only the counts change until the reader returns.
            if self.state.following || w.get_log_rows().row_count() == 0 {
                self.render(w);
            } else {
                self.render_counts(w);
            }
        }
    }
    pub fn accept_snapshot(&mut self, w: &AppWindow, reset: u64, entries: Vec<Entry>) {
        if w.get_page() != 5 {
            return;
        }
        if reset < self.reset_seen {
            return;
        }
        if reset != self.reset_seen {
            self.reset_seen = reset;
            self.clear_pending = false;
            self.state.clear();
            self.state.accept(entries);
            self.render(w);
            return;
        } else if self.clear_pending {
            return;
        }
        self.accept(w, entries);
    }
    fn render(&self, w: &AppWindow) {
        w.set_log_following(self.state.following);
        let visible = self.state.visible();
        let rows = visible
            .iter()
            .rev()
            .map(|e| {
                let p = &e.parsed;
                let (title, message, rule, proxy, source) = if let Some(r) = &p.route {
                    (
                        r.destination.clone(),
                        r.error.clone(),
                        if r.rule.is_empty() { String::new() } else { format!("{} → ", r.rule) },
                        r.proxy.clone(),
                        [p.tag.as_str(), r.source.as_str(), r.source_detail.as_str()]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("  ·  "),
                    )
                } else {
                    (
                        p.message.clone(),
                        String::new(),
                        String::new(),
                        String::new(),
                        p.tag.clone(),
                    )
                };
                LogDisplay {
                    id: e.id.to_string().into(),
                    time: e.time.clone().into(),
                    level: e.level.clone().into(),
                    title: title.into(),
                    message: message.into(),
                    rule: rule.into(),
                    proxy: proxy.into(),
                    source: source.into(),
                }
            })
            .collect();
        w.set_log_rows(crate::ui_models::sync_feed(&w.get_log_rows(), rows, |row| row.id.clone()));
        if visible.is_empty() {
            self.scroll_settle.stop();
            w.set_log_scroll_active(false);
            w.set_log_seek_end(false);
            self.dismiss_bar(w);
        }
        self.refresh_hint(w);
        self.render_counts(w);
    }
    fn render_counts(&self, w: &AppWindow) {
        let visible = self.state.visible();
        w.set_log_count(format!("{} / {} 条", visible.len(), self.state.entries.len()).into());
        w.set_log_empty(
            if self.state.query.trim().is_empty() && self.state.levels.is_empty() {
                "暂无日志"
            } else {
                "没有匹配的日志"
            }
            .into(),
        );
        let chips: Vec<_> = self
            .state
            .offered()
            .into_iter()
            .map(|(level, count, selected)| RequestChip {
                kind: "level".into(),
                value: level.clone().into(),
                label: format!("{level}  {count}").into(),
                selected,
            })
            .collect();
        w.set_log_chips(ModelRc::new(VecModel::from(chips)));
    }
}
