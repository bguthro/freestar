// SPDX-License-Identifier: GPL-3.0-or-later
//! Freestar's open replacement for the stock guider: the 4400 JSON server, the mount driver and the serial bridge.
pub mod axis;
pub mod bridge;
pub mod config;
pub mod guiding;
pub mod host;
pub mod limits;
pub mod methods;
pub mod mount;
pub mod protocol;
pub mod pulse;
pub mod server;
pub mod startup;
pub mod trace;

use std::collections::HashSet;
use std::sync::Mutex;

/// Log a problem once per process under `key`, so a client that retries does not fill the journal.
/// Never pass mount replies that may hold coordinates, or any secret.
pub fn warn_once(key: &str, message: &str) {
    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut guard = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if guard.get_or_insert_with(HashSet::new).insert(key.to_owned()) {
        eprintln!("freestar-guider: {message}");
    }
}
