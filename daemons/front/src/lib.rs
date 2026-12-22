// SPDX-License-Identifier: GPL-3.0-or-later
//! Freestar's front for TCP 4700: the signed handshake and rpc1 encryption with clients, plain JSON to the stock
//! imager on 127.0.0.1:4700.
pub mod backend;
pub mod config;
mod dispatch;
mod dither;
mod events;
mod goto;
mod initialize;
mod moon;
mod mosaic;
mod mount;
mod plan;
pub mod net;
pub mod recorder;
pub mod route;
pub mod session;
pub use freestar_sun as sun;

use std::collections::HashSet;
use std::sync::Mutex;

/// Log a problem once per process under `key`, so a client that retries does not fill the journal.
/// Never pass request or reply bodies, or any key, secret or session value.
pub fn warn_once(key: &str, message: &str) {
    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut guard = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if guard.get_or_insert_with(HashSet::new).insert(key.to_owned()) {
        eprintln!("freestar-front: {message}");
    }
}
