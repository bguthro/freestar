// SPDX-License-Identifier: GPL-3.0-or-later
//! Freestar's open replacement for the stock imager's album/file socket (TCP 4801).
pub mod avi;
pub mod config;
pub mod fits;
pub mod imaging;
pub mod logs;
pub mod methods;
pub mod protocol;
pub mod server;
pub mod store;
pub mod zip;

#[cfg(test)]
pub(crate) mod testutil;

use std::collections::HashSet;
use std::sync::Mutex;

/// Log a problem once per process under `key` (a source that cannot be read, a bad config value), so a
/// client that asks every few seconds does not fill the journal. Never pass file contents or secrets.
pub fn warn_once(key: &str, message: &str) {
    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut guard = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = guard.get_or_insert_with(HashSet::new);
    if seen.insert(key.to_owned()) {
        eprintln!("freestar-image-filer: {message}");
    }
}
