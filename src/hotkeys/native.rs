// Adapted from FlClash hotkey/service.rs; Flutter StreamSink replaced by polling.
use super::{keys, owner, Failure as HotKeyFailure, Spec as HotKeySpec};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::{collections::BTreeMap, sync::Mutex};
static IDS: Mutex<BTreeMap<u32, u32>> = Mutex::new(BTreeMap::new());
pub struct Registry {
    manager: Option<GlobalHotKeyManager>,
    registered: Vec<HotKey>,
}

impl Registry {
    pub const fn new() -> Self {
        Self {
            manager: None,
            registered: Vec::new(),
        }
    }

    fn ensure_manager(&mut self) -> Result<&GlobalHotKeyManager, String> {
        if self.manager.is_none() {
            let manager = GlobalHotKeyManager::new()
                .map_err(|e| format!("Failed to create the hotkey manager: {e}"))?;
            self.manager = Some(manager);
        }
        Ok(self.manager.as_ref().expect("manager was just created"))
    }

    pub fn replace(&mut self, specs: Vec<HotKeySpec>) -> Result<Vec<HotKeyFailure>, String> {
        let previous = std::mem::take(&mut self.registered);
        let manager = self.ensure_manager()?;
        let _ = manager.unregister_all(&previous);

        let _ = GlobalHotKeyEvent::receiver().try_iter().count();
        let mut ids = BTreeMap::new();
        let mut failures = Vec::new();
        let mut registered = Vec::new();
        for spec in specs {
            let outcome = keys::to_hot_key(&spec).and_then(|hot_key| {
                manager
                    .register(hot_key)
                    .map(|_| hot_key)
                    .map_err(|e| e.to_string())
            });
            match outcome {
                Ok(hot_key) => {
                    ids.insert(hot_key.id(), spec.id);
                    registered.push(hot_key);
                }
                Err(reason) => failures.push(HotKeyFailure {
                    id: spec.id,
                    reason,
                }),
            }
        }
        self.registered = registered;
        *IDS.lock()
            .map_err(|e| format!("Hotkey id lock poisoned: {e}"))? = ids;
        Ok(failures)
    }
}

pub fn set(specs: Vec<HotKeySpec>) -> Result<Vec<HotKeyFailure>, String> {
    owner::with_registry(move |registry| registry.replace(specs))?
}
pub fn events() -> Vec<u32> {
    GlobalHotKeyEvent::receiver()
        .try_iter()
        .filter(|e| e.state() == HotKeyState::Pressed)
        .filter_map(|e| IDS.lock().ok()?.get(&e.id()).copied())
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "brief Windows registration/conflict check; never sends keyboard input or dispatches application actions"]
    fn owner_registration_pause_resume_conflicts_and_cleanup() {
        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = set(Vec::new());
            }
        }
        let _guard = Guard;
        let spec = (0x70068..=0x70073)
            .rev()
            .find_map(|key| {
                let s = HotKeySpec {
                    id: 1,
                    key,
                    modifiers: vec![
                        crate::hotkeys::Modifier::Control,
                        crate::hotkeys::Modifier::Alt,
                        crate::hotkeys::Modifier::Shift,
                    ],
                };
                set(vec![s.clone()])
                    .ok()
                    .filter(|failed| failed.is_empty())
                    .map(|_| s)
            })
            .expect("no unused test combination available");
        let key = keys::to_hot_key(&spec).unwrap();
        let competing = GlobalHotKeyManager::new().unwrap();
        assert!(competing.register(key).is_err());
        assert!(set(Vec::new()).unwrap().is_empty());
        competing.register(key).unwrap();
        let failed = set(vec![spec.clone()]).unwrap();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].id, 1);
        competing.unregister(key).unwrap();
        assert!(set(vec![spec]).unwrap().is_empty());
        assert!(set(Vec::new()).unwrap().is_empty());
        competing.register(key).unwrap();
        competing.unregister(key).unwrap();
    }
}
