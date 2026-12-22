//! rust_api network/mod.rs (v0.9.7): the desktop network observer. The
//! readings and their comparison are `facts.rs`, the Windows reader
//! `windows.rs`; the settled state goes to a callback instead of a Dart
//! stream.
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod facts;
#[cfg(windows)]
mod windows;

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// api/network.dart NetworkState.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkState {
    pub wifi: bool,
    pub vpn: bool,
    /// Names the desktop's default uplink, its gateway and its networks, and the sleep it was
    /// read after; `None` without a default route. Compared for equality only.
    pub uplink: Option<String>,
}

/// One switch reaches the OS as a burst of interface, address and route
/// notifications. Kept short because a late report leaves the Core resolving
/// with the old network's DNS cache, while an extra one costs only a cache
/// clear.
const QUIET: Duration = Duration::from_millis(300);
const MAX_DELAY: Duration = Duration::from_secs(1);

enum Signal {
    Listen,
    Changed,
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone)]
pub struct Notifier(Sender<Signal>);

impl Notifier {
    pub fn changed(&self) {
        let _ = self.0.send(Signal::Changed);
    }
}

/// The current reading, the one `listen` last published.
pub fn state() -> Option<NetworkState> {
    platform::state()
}

/// Starts the watcher: `changed` runs once with the current state, then once
/// per settled change that moved the reading.
pub fn listen(changed: impl Fn(NetworkState) + Send + 'static) -> Option<()> {
    let (sender, receiver) = mpsc::channel();
    #[cfg(windows)]
    {
        windows::watch(Notifier(sender.clone()));
        windows::refresh();
    }
    let _ = sender.send(Signal::Listen);
    std::thread::Builder::new()
        .name("network-watch".to_owned())
        .spawn(move || {
            // Keeps a sender, as the platform's registrations do, so the
            // loop lives for the process.
            let _sender = sender;
            run(receiver, changed)
        })
        .ok()
        .map(|_| ())
}

/// Pooled connections do not outlive a sleep, and the uplink can read the same after one.
struct Wakes {
    slept: Duration,
    count: u64,
}

impl Wakes {
    fn new(slept: Duration) -> Self {
        Self { slept, count: 0 }
    }

    fn stamp(&mut self, uplink: Option<String>, slept: Duration) -> Option<String> {
        if slept > self.slept + Duration::from_secs(1) {
            self.count += 1;
        }
        self.slept = slept;
        uplink.map(|uplink| format!("{} {uplink}", self.count))
    }
}

fn run(receiver: Receiver<Signal>, changed: impl Fn(NetworkState)) {
    let mut wakes = Wakes::new(platform::slept());
    while let Ok(signal) = receiver.recv() {
        if matches!(signal, Signal::Changed) && !settle(&receiver, QUIET, MAX_DELAY) {
            return;
        }
        let Some(mut state) = platform::state() else {
            continue;
        };
        state.uplink = wakes.stamp(state.uplink, platform::slept());
        changed(state);
    }
}

/// Waits until `quiet` passes without a signal, or `max` since the first one;
/// false once every sender is gone.
fn settle(receiver: &Receiver<Signal>, quiet: Duration, max: Duration) -> bool {
    let deadline = Instant::now() + max;
    loop {
        let wait = quiet.min(deadline.saturating_duration_since(Instant::now()));
        if wait.is_zero() {
            return true;
        }
        match receiver.recv_timeout(wait) {
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

#[cfg(windows)]
mod platform {
    pub use super::windows::{slept, state};
}

#[cfg(not(windows))]
mod platform {
    pub fn state() -> Option<super::NetworkState> {
        None
    }

    pub fn slept() -> std::time::Duration {
        std::time::Duration::ZERO
    }
}

/// CoreAction.reportNetworkChange: only another default uplink strands the
/// open connections. Any other change, losing the uplink included, leaves
/// them to the Core's soft path. `last` is the uplink of the previous report.
pub fn interface_changed(last: Option<&Option<String>>, uplink: Option<&str>) -> bool {
    match (last, uplink) {
        (Some(last), Some(uplink)) => last.as_deref() != Some(uplink),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_another_uplink_is_an_interface_change() {
        let lan = Some("0 lan".to_owned());
        assert!(!interface_changed(None, Some("0 lan")));
        assert!(!interface_changed(Some(&lan), Some("0 lan")));
        assert!(interface_changed(Some(&lan), Some("0 wifi")));
        assert!(!interface_changed(Some(&lan), None));
        assert!(interface_changed(Some(&None), Some("0 lan")));
    }

    #[test]
    fn the_same_uplink_after_a_sleep_is_another() {
        let uplink = || Some("en0".to_owned());
        let mut wakes = Wakes::new(Duration::from_secs(60));
        let awake = wakes.stamp(uplink(), Duration::from_secs(60));
        assert_eq!(wakes.stamp(uplink(), Duration::from_millis(60_400)), awake);

        let woken = wakes.stamp(uplink(), Duration::from_secs(3_600));
        assert_ne!(woken, awake);
        assert_eq!(wakes.stamp(uplink(), Duration::from_secs(3_600)), woken);
    }

    #[test]
    fn a_sleep_seen_without_an_uplink_still_marks_the_next_one() {
        let uplink = || Some("en0".to_owned());
        let mut wakes = Wakes::new(Duration::ZERO);
        let awake = wakes.stamp(uplink(), Duration::ZERO);

        assert_eq!(wakes.stamp(None, Duration::from_secs(30)), None);
        assert_ne!(wakes.stamp(uplink(), Duration::from_secs(30)), awake);
    }

    #[test]
    fn settles_once_the_burst_goes_quiet() {
        let (sender, receiver) = mpsc::channel();
        let started = Instant::now();
        let burst = std::thread::spawn(move || {
            for _ in 0..5 {
                sender.send(Signal::Changed).unwrap();
                std::thread::sleep(Duration::from_millis(20));
            }
            sender
        });
        assert!(settle(&receiver, Duration::from_millis(80), Duration::from_secs(5)));
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(160), "{elapsed:?}");
        drop(burst.join());
    }

    #[test]
    fn a_burst_that_never_stops_settles_at_the_cap() {
        let (sender, receiver) = mpsc::channel();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = stop.clone();
        let burst = std::thread::spawn(move || {
            while !flag.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = sender.send(Signal::Changed);
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let started = Instant::now();
        assert!(settle(&receiver, Duration::from_millis(50), Duration::from_millis(200)));
        assert!(started.elapsed() < Duration::from_millis(400));
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        burst.join().unwrap();
    }

    #[test]
    fn stops_when_the_watchers_are_gone() {
        let (sender, receiver) = mpsc::channel::<Signal>();
        drop(sender);
        assert!(!settle(&receiver, Duration::from_millis(50), Duration::from_secs(1)));
    }

    #[cfg(windows)]
    #[test]
    fn the_platform_reader_answers() {
        // The machine may be on any network; only that the calls return.
        windows::refresh();
        let _ = state();
        let _ = platform::slept();
    }
}
