//! FlClash actions/proxies.dart and common/function.dart selection debounce.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
pub const DEBOUNCE: Duration = Duration::from_millis(600);
pub const TIMEOUTS: [u64; 5] = [500, 1000, 2000, 5000, 8000];
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub close_connections: bool,
    pub delay_timeout: u64,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            close_connections: true,
            delay_timeout: crate::delay::TIMEOUT,
        }
    }
}
impl Preferences {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            TIMEOUTS.contains(&self.delay_timeout),
            "无效的延迟测试超时选项"
        );
        Ok(())
    }
}
struct Pending {
    value: String,
    due: Instant,
}
#[derive(Default)]
pub struct Queue(BTreeMap<String, Pending>);
impl Queue {
    pub fn active(&self) -> bool {
        !self.0.is_empty()
    }
    pub fn value(&self, group: &str) -> Option<&str> {
        self.0.get(group).map(|p| p.value.as_str())
    }
    pub fn push(&mut self, group: &str, value: String, now: Instant) {
        self.0.insert(
            group.into(),
            Pending {
                value,
                due: now + DEBOUNCE,
            },
        );
    }
    pub fn take(&mut self, now: Instant, all: bool) -> Vec<(String, String)> {
        let groups: Vec<_> = self
            .0
            .iter()
            .filter(|(_, p)| all || p.due <= now)
            .map(|(g, _)| g.clone())
            .collect();
        groups
            .into_iter()
            .map(|g| {
                let p = self.0.remove(&g).unwrap();
                (g, p.value)
            })
            .collect()
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn choices_debounce_per_group_keep_latest_and_can_flush() {
        let t = Instant::now();
        let mut q = Queue::default();
        q.push("a", "one".into(), t);
        q.push("b", "two".into(), t);
        q.push("a", "three".into(), t + Duration::from_millis(300));
        assert_eq!(q.value("a"), Some("three"));
        assert!(q.take(t + Duration::from_millis(599), false).is_empty());
        assert_eq!(
            q.take(t + DEBOUNCE, false),
            vec![("b".into(), "two".into())]
        );
        assert_eq!(
            q.take(t + DEBOUNCE, true),
            vec![("a".into(), "three".into())]
        );
        assert!(!q.active());
        q.push("a", "".into(), t);
        q.clear();
        assert!(!q.active());
        assert!(Preferences {
            delay_timeout: 3000,
            ..Default::default()
        }
        .validate()
        .is_err());
    }
}
