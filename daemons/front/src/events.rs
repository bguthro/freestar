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
    pub(crate) fn add(&self, l: Weak<dyn Listener>) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(l);
    }

    /// Sends the line to every live client, dropping those that are gone; the count of clients left.
    pub(crate) fn broadcast(&self, line: &str) -> usize {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|w| w.upgrade().is_some_and(|l| l.deliver(line)));
        g.len()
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
