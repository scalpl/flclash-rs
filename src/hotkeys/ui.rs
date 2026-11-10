use super::*;
use crate::{AppWindow, HotKeyRow};
use slint::winit_030::{
    winit::{
        event::{ElementState, WindowEvent},
        keyboard::{KeyCode, PhysicalKey},
    },
    EventResult, WinitWindowAccessor,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{cell::RefCell, collections::HashSet, rc::Rc};
struct Draft {
    action: Action,
    key: Option<u32>,
    modifiers: BTreeSet<Modifier>,
    unsupported: bool,
}
pub struct Controller {
    bindings: Vec<Binding>,
    failures: BTreeMap<Action, String>,
    registry: Registry,
    draft: Option<Draft>,
    held: HashSet<KeyCode>,
    modifiers: BTreeSet<Modifier>,
}
fn modifier(code: KeyCode) -> Option<Modifier> {
    Some(match code {
        KeyCode::ControlLeft | KeyCode::ControlRight => Modifier::Control,
        KeyCode::AltLeft | KeyCode::AltRight => Modifier::Alt,
        KeyCode::ShiftLeft | KeyCode::ShiftRight => Modifier::Shift,
        KeyCode::SuperLeft | KeyCode::SuperRight => Modifier::Meta,
        KeyCode::CapsLock => Modifier::CapsLock,
        KeyCode::Fn => Modifier::Fn,
        _ => return None,
    })
}
impl Controller {
    pub fn new(window: &AppWindow, bindings: Vec<Binding>, enabled: bool) -> Self {
        let mut registry = Registry::new(enabled);
        let failures = registry.replace(&bindings);
        let c = Self {
            bindings,
            failures,
            registry,
            draft: None,
            held: HashSet::new(),
            modifiers: BTreeSet::new(),
        };
        c.publish(window);
        c
    }
    pub fn update(&mut self, window: &AppWindow, bindings: Vec<Binding>) {
        if self.bindings != bindings {
            self.bindings = bindings;
            if self.draft.is_none() {
                self.failures = self.registry.replace(&self.bindings);
            }
            self.publish(window);
        }
    }
    pub fn rows(&self) -> Vec<HotKeyRow> {
        SECTIONS
            .iter()
            .flat_map(|(section, actions)| {
                actions.iter().enumerate().map(move |(i, action)| {
                    let binding = self.bindings.iter().find(|b| b.action == *action);
                    HotKeyRow {
                        id: action.id() as i32,
                        section: if i == 0 { (*section).into() } else { "".into() },
                        label: action.label().into(),
                        combination: binding
                            .map(Binding::label)
                            .unwrap_or_else(|| "未设置".into())
                            .into(),
                        bound: binding.is_some(),
                        failure: self
                            .failures
                            .get(action)
                            .cloned()
                            .unwrap_or_default()
                            .into(),
                    }
                })
            })
            .collect()
    }
    fn publish(&self, window: &AppWindow) {
        window.set_hotkey_rows(ModelRc::new(VecModel::from(self.rows())));
        self.publish_draft(window);
    }
    fn publish_draft(&self, window: &AppWindow) {
        let Some(d) = &self.draft else {
            return;
        };
        window.set_hotkey_title(d.action.label().into());
        window.set_hotkey_has_binding(self.bindings.iter().any(|b| b.action == d.action));
        let binding = d.key.map(|key| Binding {
            action: d.action,
            key,
            modifiers: d.modifiers.clone(),
        });
        let valid = binding.as_ref().is_some_and(Binding::valid);
        window.set_hotkey_can_save(valid);
        let text = if let Some(b) = &binding {
            b.label()
        } else if !d.modifiers.is_empty() {
            format!(
                "{} + …",
                d.modifiers
                    .iter()
                    .map(|m| m.label())
                    .collect::<Vec<_>>()
                    .join(" + ")
            )
        } else {
            "请按下组合键".into()
        };
        window.set_hotkey_draft(text.into());
        let note = if d.unsupported {
            "此按键不能注册为全局快捷键".into()
        } else if binding.is_some() && !valid {
            "快捷键必须包含 Ctrl、Alt、Shift 或 Win".into()
        } else if let Some(conflict) = binding.as_ref().and_then(|next| {
            self.bindings
                .iter()
                .find(|b| b.action != next.action && b.same_combination(next))
        }) {
            format!(
                "此组合已用于“{}”，保存后将转移到当前操作。",
                conflict.action.label()
            )
        } else {
            String::new()
        };
        window.set_hotkey_note(note.into());
    }
    pub fn open(&mut self, window: &AppWindow, id: i32) {
        if let Some(action) = Action::from_id(id) {
            self.draft = Some(Draft {
                action,
                key: None,
                modifiers: BTreeSet::new(),
                unsupported: false,
            });
            let _ = self.registry.replace(&[]);
            let _ = self.registry.events();
            window.set_hotkey_recording(true);
            self.publish_draft(window);
        }
    }
    pub fn close(&mut self, window: &AppWindow) {
        self.draft = None;
        window.set_hotkey_recording(false);
        self.failures = self.registry.replace(&self.bindings);
        let _ = self.registry.events();
        self.publish(window);
    }
    pub fn finish(
        &mut self,
        window: &AppWindow,
        operation: &str,
    ) -> Option<(Action, Option<Binding>)> {
        let d = self.draft.as_ref()?;
        let change = match operation {
            "save" => {
                let b = Binding {
                    action: d.action,
                    key: d.key?,
                    modifiers: d.modifiers.clone(),
                };
                if !b.valid() {
                    return None;
                }
                Some((d.action, Some(b)))
            }
            "remove" => Some((d.action, None)),
            _ => None,
        };
        self.close(window);
        change
    }
    fn capture(&mut self, window: &AppWindow, key: Option<u32>, modifiers: BTreeSet<Modifier>) {
        if key == Some(0x70029) && modifiers.is_empty() {
            self.close(window);
            return;
        }
        if let Some(d) = self.draft.as_mut() {
            d.key = key;
            d.modifiers = modifiers;
            d.unsupported = key.is_none();
            self.publish_draft(window);
        }
    }
    pub fn physical(&mut self, window: &AppWindow, code: KeyCode, pressed: bool) {
        if pressed {
            self.held.insert(code);
        } else {
            self.held.remove(&code);
        }
        if self.draft.is_none() {
            return;
        }
        let modifiers = self
            .modifiers
            .iter()
            .copied()
            .chain(self.held.iter().filter_map(|code| modifier(*code)))
            .collect();
        if modifier(code).is_some() {
            if pressed || self.draft.as_ref().is_some_and(|d| d.key.is_none()) {
                if let Some(d) = self.draft.as_mut() {
                    d.key = None;
                    d.modifiers = modifiers;
                    d.unsupported = false;
                }
                self.publish_draft(window);
            }
        } else if pressed {
            self.capture(window, physical::usage(code), modifiers);
        }
    }
    pub fn events(&self) -> Vec<Action> {
        let events = self.registry.events();
        if self.draft.is_some() {
            Vec::new()
        } else {
            events
        }
    }
    pub fn shutdown(&mut self, window: &AppWindow) {
        self.draft = None;
        window.set_hotkey_recording(false);
        let _ = self.registry.replace(&[]);
    }
}
pub fn install(
    window: &AppWindow,
    bindings: Vec<Binding>,
    enabled: bool,
    on_save: impl Fn(Action, Option<Binding>) + 'static,
) -> Rc<RefCell<Controller>> {
    let c = Rc::new(RefCell::new(Controller::new(window, bindings, enabled)));
    let save = Rc::new(on_save);
    let controller = c.clone();
    let weak = window.as_weak();
    window.on_hotkey_edit(move |id| {
        if let Some(w) = weak.upgrade() {
            controller.borrow_mut().open(&w, id);
        }
    });
    let controller = c.clone();
    let weak = window.as_weak();
    let commit = save.clone();
    window.on_hotkey_finish(move |operation| {
        if let Some(w) = weak.upgrade() {
            let change = controller.borrow_mut().finish(&w, &operation);
            if let Some((action, binding)) = change {
                commit(action, binding);
            }
        }
    });
    let commit = save;
    window.on_hotkey_remove(move |id| {
        if let Some(action) = Action::from_id(id) {
            commit(action, None);
        }
    });
    // The real backend intercepts physical winit events before Slint. This
    // fallback lets isolated/offscreen tests exercise the recorder as well.
    let controller = c.clone();
    let weak = window.as_weak();
    window.on_hotkey_input(move |text, control, alt, shift, meta| {
        if let Some(w) = weak.upgrade() {
            let mut mods = BTreeSet::new();
            for (held, modifier) in [
                (control, Modifier::Control),
                (alt, Modifier::Alt),
                (shift, Modifier::Shift),
                (meta, Modifier::Meta),
            ] {
                if held {
                    mods.insert(modifier);
                }
            }
            let chars = text.chars().collect::<Vec<_>>();
            let escape: slint::SharedString = slint::platform::Key::Escape.into();
            let key = if chars.len() == 1 && chars[0].is_ascii_alphabetic() {
                Some(0x70004 + (chars[0].to_ascii_uppercase() as u32 - 'A' as u32))
            } else if text == escape {
                Some(0x70029)
            } else {
                None
            };
            controller.borrow_mut().capture(&w, key, mods);
        }
    });
    let controller = c.clone();
    let weak = window.as_weak();
    window.window().on_winit_window_event(move |_, event| {
        let Some(w) = weak.upgrade() else {
            return EventResult::Propagate;
        };
        let mut c = controller.borrow_mut();
        match event {
            WindowEvent::ModifiersChanged(mods) => {
                let s = mods.state();
                c.modifiers = [
                    (s.control_key(), Modifier::Control),
                    (s.alt_key(), Modifier::Alt),
                    (s.shift_key(), Modifier::Shift),
                    (s.super_key(), Modifier::Meta),
                ]
                .into_iter()
                .filter_map(|(held, m)| held.then_some(m))
                .collect();
                if c.draft.as_ref().is_some_and(|d| d.key.is_none()) {
                    let modifiers = c.modifiers.clone();
                    if let Some(d) = c.draft.as_mut() {
                        d.modifiers = modifiers;
                    }
                    c.publish_draft(&w);
                }
            }
            WindowEvent::Focused(false) => {
                c.held.clear();
                c.modifiers.clear();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let recording = c.draft.is_some();
                if let PhysicalKey::Code(code) = event.physical_key {
                    c.physical(&w, code, event.state == ElementState::Pressed);
                }
                if recording {
                    return EventResult::PreventDefault;
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
    c
}
