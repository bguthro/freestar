// SPDX-License-Identifier: GPL-3.0-or-later
//! Seeding: at every start, before READY, each write-through method's values are read from stock through the
//! classification's `seed_getter`, keeping only the owned members. Stock is the source of truth while it runs.
use crate::classification::Classification;
use crate::state::State;
use crate::stock::{StockClient, StockError};
use serde_json::{Map, Value};
use std::sync::Mutex;
use std::time::Duration;

/// Reads every write-through value from stock into `state` (under the write-through method's name). All getters are
/// called before anything changes, so a failure leaves `state` as it was. An owned member stock does not report keeps
/// its stored value.
pub fn run(stock: &StockClient, cls: &Classification, state: &mut State) -> Result<(), StockError> {
    let mut read = Vec::new();
    let mut wts: Vec<_> = cls.write_throughs().collect();
    wts.sort_by_key(|w| w.0);
    for (method, owned, getter) in wts {
        let result = stock.call(getter, None)?;
        let Some(obj) = result.as_object() else { return Err(StockError::Malformed) };
        let mut kept = Map::new();
        for m in owned {
            match obj.get(m) {
                Some(v) => {
                    kept.insert(m.clone(), v.clone());
                }
                None => crate::warn_once(&format!("seed-{method}-{m}"), &format!("{getter} does not report {m}; keeping the stored value")),
            }
        }
        read.push((method, kept));
    }
    for (method, kept) in read {
        let mut merged = state.get(method).and_then(Value::as_object).cloned().unwrap_or_default();
        merged.extend(kept);
        state.set(method, Value::Object(merged));
    }
    Ok(())
}

/// Delays that double from `first` up to `cap`.
pub struct Backoff {
    next: Duration,
    cap: Duration,
}

impl Backoff {
    pub fn new(first: Duration, cap: Duration) -> Backoff {
        Backoff { next: first, cap }
    }

    pub fn next_delay(&mut self) -> Duration {
        let d = self.next;
        self.next = (self.next * 2).min(self.cap);
        d
    }
}

/// Seeds until stock answers, waiting with backoff between attempts (stock being down is never a reason to stop),
/// then calls `ready`. Returns the number of attempts.
pub fn until_seeded(stock: &StockClient, cls: &Classification, state: &Mutex<State>, first: Duration, cap: Duration, ready: impl FnOnce()) -> u32 {
    let mut backoff = Backoff::new(first, cap);
    let mut attempts = 0u32;
    loop {
        attempts += 1;
        let mut s = state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match run(stock, cls, &mut s) {
            Ok(()) => {
                *state.lock().unwrap_or_else(|e| e.into_inner()) = s;
                if attempts > 1 {
                    eprintln!("freestar-system: seeded from the imager after {attempts} attempts");
                }
                ready();
                return attempts;
            }
            Err(e) => {
                if attempts == 1 || attempts.is_multiple_of(30) {
                    eprintln!("freestar-system: cannot seed from the imager yet ({e}); retrying (attempt {attempts})");
                }
                std::thread::sleep(backoff.next_delay());
            }
        }
    }
}

#[cfg(test)]
#[path = "seed_tests.rs"]
mod tests;
