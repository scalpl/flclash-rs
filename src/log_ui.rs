//! Native list adapter; parsing/search rules live in logs.rs, I/O in worker.rs.
//!
//! logs.dart lays the feed on a reversed axis: the newest record is on top
//! and following keeps the list at the top. While the reader is away from the
//! top the shown rows stay put (as the requests page does), so records
//! arriving above never move what is being read.
use crate::{
    logs::{self, Entry, View},
    worker::Command,
    AppWindow, LogColumn, LogDetail, LogDisplay, LogStatus,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::mpsc::SyncSender};
#[derive(Default)]
pub struct Controller {
    state: View,
    scroll_settle: slint::Timer,
    reset_seen: u64,
    clear_pending: bool,
    bar_idle: slint::Timer,
    hint_idle: slint::Timer,
    /// TableColumnWidthsMixin: the widths the columns were dragged to, kept
    /// in appSetting.tableColumnWidths["logs"].
    widths: BTreeMap<String, f64>,
    table_width: f64,
    drag: Option<([f64; 4], BTreeMap<String, f64>)>,
    /// The record whose details show.
    selected: Option<u64>,
}
/// The statuses' labels: all, else the level's own name.
fn status_label(status: &str) -> &str {
    if status.is_empty() {
        "全部"
    } else {
        status
    }
}
pub fn install(
    w: &AppWindow,
    commands: SyncSender<Command>,
    widths: BTreeMap<String, f64>,
) -> Rc<RefCell<Controller>> {
    let controller = Rc::new(RefCell::new(Controller {
        widths,
        ..Default::default()
    }));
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
                        crate::banners::show(&format!("导出暂不可用，请稍后重试：{error}"), crate::banners::Level::Error);
                    }
                }
                Ok(None) => {}
                Err(error) => crate::banners::show(&error.to_string(), crate::banners::Level::Error),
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
            "status" => ctl.state.pick(&value),
            "metrics" => {
                if let Ok(width) = value.parse::<f64>() {
                    if width.is_finite() && width > 0.0 && width != ctl.table_width {
                        ctl.table_width = width;
                        ctl.render_columns(&w);
                    }
                }
                return;
            }
            "resize-start" => {
                ctl.drag = Some((logs::column_widths(ctl.table_width, &ctl.widths), ctl.widths.clone()));
                return;
            }
            "resize-live" => {
                let (id, delta) = value.split_once('|').unwrap_or_default();
                let index = logs::COLUMNS.iter().position(|(column, _, _)| *column == id);
                if let (Some((widths, saved)), Some(index), Ok(delta)) =
                    (&ctl.drag, index, delta.parse::<f64>())
                {
                    ctl.widths = logs::resize_columns(*widths, saved, index, delta);
                    ctl.render_columns(&w);
                }
                return;
            }
            "resize-end" | "resize-reset" => {
                ctl.drag = None;
                if kind == "resize-reset" {
                    ctl.widths.clear();
                    ctl.render_columns(&w);
                }
                if let Ok(json) = serde_json::to_string(&ctl.widths) {
                    let _ = commands.try_send(Command::Tool("log-column-widths".into(), vec![json]));
                }
                return;
            }
            "open" => {
                let Some(e) = ctl.state.entry(value.as_str()) else {
                    return;
                };
                let route = e.parsed.route.clone().unwrap_or_default();
                w.set_log_detail(LogDetail {
                    time: e.time.clone().into(),
                    level: e.level.clone().into(),
                    tag: e.parsed.tag.clone().into(),
                    routed: e.parsed.route.is_some(),
                    destination: route.destination.into(),
                    app: route.source_detail.into(),
                    rule: route.rule.into(),
                    proxy: route.proxy.into(),
                    error: route.error.into(),
                    payload: e.payload.clone().into(),
                });
                ctl.selected = Some(e.id);
                w.set_log_selected(value);
                return;
            }
            "detail-closed" => {
                ctl.selected = None;
                w.set_log_selected("".into());
                return;
            }
            "copy" => {
                if let Some(e) = ctl.state.entry(value.as_str()) {
                    crate::banners::copy(&e.copy_text(), crate::banners::Level::Info);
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
    pub fn apply_widths(&mut self, w: &AppWindow, saved: Option<&BTreeMap<String, f64>>) {
        if self.drag.is_some() || saved.map_or(self.widths.is_empty(), |widths| widths == &self.widths) {
            return;
        }
        self.widths = saved.cloned().unwrap_or_default();
        self.render_columns(w);
    }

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
            .and_then(|row| self.state.entry(row.id.as_str()))
            .map(|entry| entry.time.as_str().into())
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
            self.state.status = "";
            w.set_log_query("".into());
            w.set_log_search_open(false);
            w.set_log_scroll_y(0.0);
            self.render_columns(w);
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
    /// _tableOf: the columns at the table's width and the dragged widths.
    fn render_columns(&self, w: &AppWindow) {
        let widths = logs::column_widths(self.table_width, &self.widths);
        let mut left = 0.0;
        let columns: Vec<_> = logs::COLUMNS
            .iter()
            .zip(widths)
            .map(|((id, label, _), size)| {
                let column = LogColumn {
                    id: (*id).into(),
                    label: (*label).into(),
                    left: left as f32,
                    size: size as f32,
                };
                left += size;
                column
            })
            .collect();
        w.set_log_columns(ModelRc::new(VecModel::from(columns)));
    }
    fn render(&self, w: &AppWindow) {
        w.set_log_following(self.state.following);
        let visible = self.state.visible();
        let count = visible.len();
        let rows = visible
            .iter()
            .rev()
            .enumerate()
            .map(|(index, e)| {
                let p = &e.parsed;
                // _LogContent: the destination and its routing, else the message.
                let (title, message, rule, proxy) = if let Some(r) = &p.route {
                    (
                        r.destination.clone(),
                        // One line: the error's first.
                        r.error.lines().next().unwrap_or_default().to_owned(),
                        if r.rule.is_empty() { String::new() } else { format!("{} → ", r.rule) },
                        r.proxy.clone(),
                    )
                } else {
                    (p.message.clone(), String::new(), String::new(), String::new())
                };
                LogDisplay {
                    id: e.id.to_string().into(),
                    time: e.time_of_day().into(),
                    level: e.level.clone().into(),
                    title: title.into(),
                    message: message.into(),
                    rule: rule.into(),
                    proxy: proxy.into(),
                    source: e.source().into(),
                    routed: p.route.is_some(),
                    striped: index % 2 == 1,
                    first: index == 0,
                    last: index + 1 == count,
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
        w.set_log_empty(
            if self.state.query.trim().is_empty() && self.state.status.is_empty() {
                "暂无日志"
            } else {
                "没有匹配的日志"
            }
            .into(),
        );
        let statuses: Vec<_> = self
            .state
            .counts()
            .into_iter()
            .map(|(status, count)| LogStatus {
                key: status.into(),
                label: status_label(status).into(),
                count: crate::dashboard_cards::grouped(count as u64).into(),
            })
            .collect();
        if let Some(shown) = statuses.iter().find(|s| s.key == self.state.status) {
            w.set_log_status_label(shown.label.clone());
            w.set_log_status_count(shown.count.clone());
        }
        w.set_log_status(self.state.status.into());
        w.set_log_statuses(crate::ui_models::sync(&w.get_log_statuses(), statuses));
    }
}
