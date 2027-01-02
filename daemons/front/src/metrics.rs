// SPDX-License-Identifier: GPL-3.0-or-later
//! The front's counters: the replies that go to clients, by method and code, and the clients. A method label is one the
//! classification or the stack routes name, else `other`, so a client cannot add series or put its own text in them.
use freestar_telemetry::Registry;
use serde::Deserialize;

/// A reply's two members that are counted; an event has no `method`, so it is not.
#[derive(Deserialize)]
struct Reply {
    method: Option<String>,
    code: Option<i64>,
}

pub(crate) fn reply(registry: &Registry, routes: &crate::route::Routes, line: &str) {
    let Ok(Reply { method: Some(method), code: Some(code) }) = serde_json::from_str(line) else { return };
    let method = if routes.knows(&method) { method.as_str() } else { "other" };
    registry.counter("freestar_front_replies_total", "Replies sent to clients, by method and code.", &[("method", method), ("code", &code.to_string())]).inc();
}

pub(crate) fn clients(registry: &Registry, now: usize) {
    registry.gauge("freestar_front_clients", "Clients connected.", &[]).set(now as f64);
}

pub(crate) fn refused(registry: &Registry) {
    registry.counter("freestar_front_refused_total", "Connections refused because the front was full.", &[]).inc();
}
