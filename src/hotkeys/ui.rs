use super::*;
use crate::{AppWindow, HotKeyRow};
use slint::winit_030::{
    winit::{
        event::{ElementState, WindowEvent},
        keyboard::{Key as WinitKey, KeyCode, NamedKey, PhysicalKey},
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
            "至少包含 Ctrl, Alt, Shift, Win 中的一个".into()
        } else if let Some(conflict) = binding.as_ref().and_then(|next| {
            self.bindings
                .iter()
                .find(|b| b.action != next.action && b.same_combination(next))
        }) {
            format!(
                "已被“{}”使用，保存后将移到这里",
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
/// hotkey_manager.dart _buildCloseShortcuts and scaffold.dart's search.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Shortcut {
    Close,
    Back,
    Find,
}
/// The logical key decides, so a key the input method is using is not taken;
/// a layout without Latin letters falls back to the key's place.
fn shortcut(key: &WinitKey, physical: PhysicalKey, control: bool, plain: bool, repeat: bool) -> Option<Shortcut> {
    if repeat {
        return None;
    }
    if plain && *key == WinitKey::Named(NamedKey::Escape) {
        return Some(Shortcut::Back);
    }
    let WinitKey::Character(text) = key else { return None };
    let is = |letter: &str, code: KeyCode| text.eq_ignore_ascii_case(letter) || (!text.is_ascii() && physical == PhysicalKey::Code(code));
    match () {
        _ if !control => None,
        _ if is("w", KeyCode::KeyW) => Some(Shortcut::Close),
        _ if is("f", KeyCode::KeyF) => Some(Shortcut::Find),
        _ => None,
    }
}
/// A menu closes as its window changes size. The new size may take away what
/// the menu hangs from, and Slint panics when that happens while it draws.
pub fn close_menus(window: &AppWindow) {
    use slint::private_unstable_api::re_exports::{PopupClosePolicy, WindowInner};
    let inner = WindowInner::from_pub(window.window());
    let menu = || inner.active_popups().last().is_some_and(|p| p.close_policy != PopupClosePolicy::NoAutoClose);
    while menu() {
        inner.close_top_popup();
    }
}
/// Tab, and the first arrow of a window without focus: what Slint would not
/// move, or would move behind a scrim. Also FocusMovedByKey._handleKey.
fn focus_key(window: &AppWindow, key: &WinitKey, shift: bool) -> bool {
    let WinitKey::Named(key) = key else {
        return false;
    };
    let arrow = matches!(key, NamedKey::ArrowUp | NamedKey::ArrowDown | NamedKey::ArrowLeft | NamedKey::ArrowRight);
    if !arrow && !matches!(key, NamedKey::Tab | NamedKey::Enter | NamedKey::Space) {
        return false;
    }
    let (any, text) = crate::key_focus::focused(window.window());
    if matches!(key, NamedKey::Tab | NamedKey::Enter) || !text {
        window.global::<crate::KeyFocus>().set_by_key(true);
    }
    match key {
        NamedKey::Tab => crate::key_focus::step(window.window(), !shift),
        _ => arrow && !any && !shift && crate::key_focus::go(window.window(), None),
    }
}
fn run_shortcut(window: &AppWindow, shortcut: Shortcut) -> EventResult {
    use slint::private_unstable_api::re_exports::WindowInner;
    use slint::private_unstable_api::re_exports::PopupClosePolicy;
    let policy = WindowInner::from_pub(window.window()).active_popups().last().map(|p| p.close_policy);
    let popup = policy.is_some();
    let taken = match shortcut {
        Shortcut::Close => {
            // Closing hides the window, which must not happen inside its
            // own event.
            let weak = window.as_weak();
            slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                if let Some(window) = weak.upgrade() {
                    window.window().dispatch_event(slint::platform::WindowEvent::CloseRequested);
                }
            });
            true
        }
        // Slint closes a menu on Escape by itself, but not a dialog.
        Shortcut::Back if policy == Some(PopupClosePolicy::NoAutoClose) => window.invoke_escape_dialog(),
        Shortcut::Back => !popup && window.invoke_escape_back(),
        Shortcut::Find if !popup || window.get_proxy_picker_open() => window.invoke_find_shortcut(),
        Shortcut::Find => policy == Some(PopupClosePolicy::NoAutoClose) && window.invoke_find_dialog(),
    };
    if taken {
        EventResult::PreventDefault
    } else {
        EventResult::Propagate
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
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                drop(c);
                close_menus(&w);
            }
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
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => {
                w.global::<crate::KeyFocus>().set_by_key(false);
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
                if event.state == ElementState::Pressed {
                    // held_escape_guard.dart: holding Escape closes one layer.
                    if event.repeat && event.logical_key == WinitKey::Named(NamedKey::Escape) {
                        return EventResult::PreventDefault;
                    }
                    let shift = c.modifiers.iter().eq([&Modifier::Shift]);
                    if (c.modifiers.is_empty() || shift) && focus_key(&w, &event.logical_key, shift) {
                        return EventResult::PreventDefault;
                    }
                    let control = c.modifiers.iter().eq([&Modifier::Control]);
                    if let Some(shortcut) = shortcut(&event.logical_key, event.physical_key, control, c.modifiers.is_empty(), event.repeat) {
                        drop(c);
                        return run_shortcut(&w, shortcut);
                    }
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_shortcuts_need_control_alone() {
        let character = |text: &str| WinitKey::Character(text.into());
        let at = |code| PhysicalKey::Code(code);
        assert_eq!(shortcut(&character("w"), at(KeyCode::KeyW), true, false, false), Some(Shortcut::Close));
        assert_eq!(shortcut(&character("F"), at(KeyCode::KeyF), true, false, false), Some(Shortcut::Find));
        assert_eq!(shortcut(&character("\u{430}"), at(KeyCode::KeyF), true, false, false), Some(Shortcut::Find));
        assert_eq!(shortcut(&character("w"), at(KeyCode::KeyW), false, true, false), None);
        assert_eq!(shortcut(&character("w"), at(KeyCode::KeyW), true, false, true), None, "a held key closes once");
        let escape = WinitKey::Named(NamedKey::Escape);
        assert_eq!(shortcut(&escape, at(KeyCode::Escape), false, true, false), Some(Shortcut::Back));
        assert_eq!(shortcut(&escape, at(KeyCode::Escape), true, false, false), None);
        // The input method is composing with it.
        assert_eq!(shortcut(&WinitKey::Named(NamedKey::Process), at(KeyCode::Escape), false, true, false), None);
    }
}
