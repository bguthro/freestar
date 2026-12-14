// SPDX-License-Identifier: GPL-3.0-or-later
//! `freestar-system`: Freestar's answers to the stock imager's system methods. `freestar-front` sends it, on
//! loopback TCP 4706, the methods the stage 1 classification gives to Freestar (`answer`, `write_through`, `refuse`).
pub mod classification;
pub mod handlers;
pub mod lowbatt;
pub mod protocol;
pub mod seed;
pub mod server;
pub mod state;
pub mod stock;
#[cfg(test)]
pub(crate) mod test_support;

pub use server::{register, Broadcaster, Ctx, Handler, Reply};

use std::collections::HashSet;
use std::sync::Mutex;

/// Log a problem once per process under `key`, so a client that retries does not fill the journal.
/// Never pass request or reply bodies.
pub fn warn_once(key: &str, message: &str) {
    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut guard = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if guard.get_or_insert_with(HashSet::new).insert(key.to_owned()) {
        eprintln!("freestar-system: {message}");
    }
}
