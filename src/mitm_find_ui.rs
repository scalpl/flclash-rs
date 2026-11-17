//! Native read-only finder. Search work is isolated from both UI and core I/O.
use crate::{
    mitm::find::{Finder, Options},
    AppWindow,
};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

#[derive(Default)]
struct State {
    sequence: slint::SharedString,
    text: Arc<str>,
    finder: Finder,
}
impl State {
    fn reset(&mut self, window: &AppWindow) {
        self.sequence = window.get_mitm_body_sequence();
        self.text = "".into();
        self.finder.reset();
        window.set_mitm_find_open(false);
        window.set_mitm_find_query("".into());
        window.set_mitm_find_case(false);
        window.set_mitm_find_regex(false);
        self.display(window);
    }
    fn display(&self, window: &AppWindow) {
        let summary = if self.finder.busy {
            "查找中…".into()
        } else if self.finder.error.is_some() {
            "查找失败或超时".into()
        } else if window.get_mitm_find_query().is_empty() {
            String::new()
        } else if self.finder.matches.is_empty() {
            "无结果".into()
        } else {
            format!(
                "{}/{}",
                self.finder.current.unwrap_or(0) + 1,
                self.finder.matches.len()
            )
        };
        window.set_mitm_find_summary(summary.into());
        window.set_mitm_find_count(self.finder.matches.len() as i32);
        let selection = self
            .finder
            .selection()
            .map(|[a, b]| [a as i32, b as i32])
            .unwrap_or([-1, -1]);
        window.set_mitm_find_anchor(selection[0]);
        window.set_mitm_find_focus(selection[1]);
        window.set_mitm_find_selection(window.get_mitm_find_selection().wrapping_add(1));
    }
    fn event(&mut self, window: &AppWindow, action: &str) {
        if action == "reset" {
            self.reset(window);
            return;
        }
        if self.sequence != window.get_mitm_body_sequence() {
            self.reset(window);
        }
        if window.get_page() != 21 || window.get_mitm_body_kind() != 1 {
            return;
        }
        match action {
            "query" => {
                if self.text.is_empty() {
                    self.text = Arc::from(window.get_mitm_body_text().as_str());
                }
                self.finder.submit(
                    self.text.clone(),
                    Options {
                        query: window.get_mitm_find_query().into(),
                        case_sensitive: window.get_mitm_find_case(),
                        regex: window.get_mitm_find_regex(),
                        whole_word: false,
                    },
                );
            }
            "previous" => self.finder.navigate(true),
            "next" => self.finder.navigate(false),
            "close" => self.finder.close(),
            _ => return,
        }
        self.display(window);
    }
    fn poll(&mut self, window: &AppWindow) {
        if self.sequence != window.get_mitm_body_sequence()
            || (window.get_page() != 21 && (self.finder.busy || !self.finder.matches.is_empty()))
        {
            self.reset(window);
        }
        if self.finder.tick() {
            self.display(window);
        }
    }
}

pub struct Controller {
    state: Rc<RefCell<State>>,
    window: slint::Weak<AppWindow>,
    _timer: Rc<slint::Timer>,
}
impl Controller {
    pub fn install(window: &AppWindow) -> Self {
        let state = Rc::new(RefCell::new(State::default()));
        let timer = Rc::new(slint::Timer::default());
        let observed = state.clone();
        let weak = window.as_weak();
        let observed_timer = timer.clone();
        window.on_mitm_find_event(move |action| {
            if let Some(window) = weak.upgrade() {
                let active = {
                    let mut state = observed.borrow_mut();
                    state.event(&window, &action);
                    state.finder.active()
                };
                if active && !observed_timer.running() {
                    Self::arm(&observed_timer, observed.clone(), window.as_weak());
                }
            }
        });
        Self {
            state,
            window: window.as_weak(),
            _timer: timer,
        }
    }
    fn arm(timer: &Rc<slint::Timer>, state: Rc<RefCell<State>>, window: slint::Weak<AppWindow>) {
        let weak_timer = Rc::downgrade(timer);
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(40),
            move || {
                let active = if let Some(window) = window.upgrade() {
                    let mut state = state.borrow_mut();
                    state.poll(&window);
                    state.finder.active()
                } else {
                    false
                };
                if !active {
                    if let Some(timer) = weak_timer.upgrade() {
                        timer.stop();
                    }
                }
            },
        );
    }
    pub fn poll(&self) {
        if let Some(window) = self.window.upgrade() {
            self.state.borrow_mut().poll(&window);
        }
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        self._timer.stop();
        self.state.borrow_mut().finder.reset();
    }
}
