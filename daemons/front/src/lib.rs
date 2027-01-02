// SPDX-License-Identifier: GPL-3.0-or-later
//! Freestar's front for TCP 4700: the signed handshake and rpc1 encryption with clients, plain JSON to the stock
//! imager on 127.0.0.1:4700.
pub mod backend;
pub mod config;
mod dispatch;
mod dither;
mod wobble;
mod guest;
pub use dither::seed_stock;
mod events;
mod goto;
mod initialize;
mod lamps;
mod metrics;
mod moon;
mod mosaic;
mod mount;
mod plan;
mod polar;
mod polar_math;
mod polar_run;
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

/// Whether a line that repeats is due: the first, then at most one every `gap`. `last` is when the one before went out.
pub(crate) fn log_due(last: &mut Option<std::time::Instant>, now: std::time::Instant, gap: std::time::Duration) -> bool {
    if last.is_some_and(|t| now.duration_since(t) < gap) {
        return false;
    }
    *last = Some(now);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_repeating_line_goes_out_the_first_time_and_then_once_a_gap() {
        let (t, gap) = (Instant::now(), Duration::from_secs(60));
        let mut last = None;
        assert!(log_due(&mut last, t, gap), "the first");
        assert!(!log_due(&mut last, t + Duration::from_secs(1), gap), "a second later");
        assert!(!log_due(&mut last, t + Duration::from_secs(59), gap), "just short of a gap");
        assert!(log_due(&mut last, t + Duration::from_secs(60), gap), "a gap after the first");
        assert!(!log_due(&mut last, t + Duration::from_secs(61), gap), "the gap counts from the last line out, not the first");
    }
}
