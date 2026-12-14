// SPDX-License-Identifier: GPL-3.0-or-later
//! The camera hand-over's events: while the flag file exists, one thread polls the stack and view daemons (`poll_events` drains each
//! daemon's queue) and hands every event to every connected client as a stock-shaped event line. A daemon that is down is skipped
//! until it is back. Events with no client connected are drained and dropped. Event bodies are never logged.
use crate::backend::{call, event_line, CALL_TIMEOUT};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// Something that can be handed an event line: a connected client. `deliver` is false once the client is gone.
pub(crate) trait Listener: Send + Sync {
    fn deliver(&self, line: &str) -> bool;
}

/// The clients to tell. Holds them weakly, so a closed client is dropped from the list by the next event.
#[derive(Default)]
pub(crate) struct Hub(Mutex<Vec<Weak<dyn Listener>>>);

impl Hub {
    /// Adds a client, dropping the ones that are gone: with the hand-over off nothing is broadcast, and reconnecting clients must not pile up.
    pub(crate) fn add(&self, l: Weak<dyn Listener>) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|w| w.strong_count() > 0);
        g.push(l);
    }

    /// Sends the line to every live client; the count of clients left. The delivery happens outside the lock, so a client that has stopped
    /// reading (a write can wait up to 30 s) holds up neither another client joining nor the next event for the others.
    pub(crate) fn broadcast(&self, line: &str) -> usize {
        let snapshot: Vec<Weak<dyn Listener>> = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let dead: Vec<Weak<dyn Listener>> = snapshot.into_iter().filter(|w| !w.upgrade().is_some_and(|l| l.deliver(line))).collect();
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|w| w.strong_count() > 0 && !dead.iter().any(|d| d.ptr_eq(w)));
        g.len()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

/// One pass: drain both daemons and broadcast what they had. Returns the number of events sent.
pub(crate) fn pump_once(sockets: &[PathBuf], hub: &Hub) -> usize {
    let mut sent = 0;
    for socket in sockets {
        let Ok(reply) = call(socket, "poll_events", &json!({}), CALL_TIMEOUT) else { continue };
        let Some(events) = reply.get("result").and_then(Value::as_array) else { continue };
        for line in events.iter().filter_map(event_line) {
            hub.broadcast(&line);
            sent += 1;
        }
    }
    sent
}

/// The pump thread's body: every `every`, if the hand-over flag exists, one pass. Never returns.
pub(crate) fn run(flag: PathBuf, sockets: Vec<PathBuf>, hub: Arc<Hub>, every: Duration) {
    loop {
        std::thread::sleep(every);
        if flag.exists() {
            pump_once(&sockets, &hub);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Instant;

    struct Blocker(Arc<AtomicBool>);
    impl Listener for Blocker {
        fn deliver(&self, _: &str) -> bool {
            while !self.0.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            true
        }
    }

    struct Counter(AtomicUsize);
    impl Listener for Counter {
        fn deliver(&self, _: &str) -> bool {
            self.0.fetch_add(1, Ordering::SeqCst);
            true
        }
    }

    #[test]
    fn a_stalled_client_does_not_hold_up_a_new_one_joining() {
        let hub = Arc::new(Hub::default());
        let release = Arc::new(AtomicBool::new(false));
        let stalled: Arc<dyn Listener> = Arc::new(Blocker(release.clone()));
        hub.add(Arc::downgrade(&stalled));
        let h = hub.clone();
        let t = std::thread::spawn(move || h.broadcast("x"));
        std::thread::sleep(Duration::from_millis(100));
        let fresh: Arc<dyn Listener> = Arc::new(Counter(AtomicUsize::new(0)));
        let t0 = Instant::now();
        hub.add(Arc::downgrade(&fresh));
        assert!(t0.elapsed() < Duration::from_millis(500), "add waited for the stalled client: {:?}", t0.elapsed());
        release.store(true, Ordering::SeqCst);
        assert_eq!(t.join().unwrap(), 2);
    }

    #[test]
    fn gone_clients_are_dropped_when_another_joins_even_with_no_event() {
        let hub = Hub::default();
        for _ in 0..5 {
            let l: Arc<dyn Listener> = Arc::new(Counter(AtomicUsize::new(0)));
            hub.add(Arc::downgrade(&l));
        }
        let keep: Arc<dyn Listener> = Arc::new(Counter(AtomicUsize::new(0)));
        hub.add(Arc::downgrade(&keep));
        assert_eq!(hub.len(), 1);
    }
}
