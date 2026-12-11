// SPDX-License-Identifier: GPL-3.0-or-later
//! A plain JSON-lines client for the stock imager on loopback (`127.0.0.1:4700`). One connection per call: write the
//! request, then read lines until the reply with this call's id, skipping the events stock sends unprompted.
use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The first request id. The stock imager is a 32-bit program and truncates ids: on the unit (2026-12-10) it echoed
/// 4706000123 as 411032827, so no reply matched, seeding timed out for ever and READY was never sent. Ids under 2^31
/// round-trip, so every id stays in `1..=i32::MAX`, starting here: well clear of the small numbers clients use, so a
/// log line is easy to tell apart.
const FIRST_ID: u64 = 470_600_000;
/// The largest id issued; the next one wraps back to `FIRST_ID`.
const LAST_ID: u64 = i32::MAX as u64;

/// A stock line longer than this ends the call.
const MAX_STOCK_LINE: u64 = 1024 * 1024;

#[derive(Debug)]
pub enum StockError {
    /// Stock is not listening (or not yet).
    Connect(io::Error),
    Io(io::Error),
    /// No reply with this call's id in time.
    Timeout,
    /// Stock closed the connection before replying.
    Closed,
    /// The reply is not a stock reply (no integer `code`), or a line is too long.
    Malformed,
    /// Stock answered with a non-zero code.
    Code { code: i64, error: String },
}

impl std::fmt::Display for StockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StockError::Connect(e) => write!(f, "cannot connect ({e})"),
            StockError::Io(e) => write!(f, "i/o error ({e})"),
            StockError::Timeout => write!(f, "no reply in time"),
            StockError::Closed => write!(f, "closed before replying"),
            StockError::Malformed => write!(f, "malformed reply"),
            StockError::Code { code, .. } => write!(f, "code {code}"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct StockClient {
    addr: SocketAddr,
    timeout: Duration,
    next: Arc<AtomicU64>,
}

impl StockClient {
    /// `timeout` bounds the connect and the whole wait for the reply.
    pub fn new(addr: SocketAddr, timeout: Duration) -> StockClient {
        StockClient { addr, timeout, next: Arc::new(AtomicU64::new(FIRST_ID)) }
    }

    /// Test seam: the next id this client issues (must be in `1..=LAST_ID`).
    #[cfg(test)]
    pub(crate) fn set_next_id(&self, n: u64) {
        assert!((1..=LAST_ID).contains(&n));
        self.next.store(n, Ordering::Relaxed);
    }

    /// The id for the next call, always in `1..=LAST_ID`. A compare-and-swap wraps the counter, so concurrent
    /// callers never see it past `LAST_ID`.
    pub(crate) fn issue_id(&self) -> u64 {
        let wrap = |n: u64| Some(if n >= LAST_ID { FIRST_ID } else { n + 1 });
        // the closure always returns Some, so this never fails
        self.next.fetch_update(Ordering::Relaxed, Ordering::Relaxed, wrap).unwrap_or(FIRST_ID)
    }

    /// Calls `method` and returns its `result` (null when absent), or the error.
    pub fn call(&self, method: &str, params: Option<&Value>) -> Result<Value, StockError> {
        let id = self.issue_id();
        let deadline = Instant::now() + self.timeout;
        let s = TcpStream::connect_timeout(&self.addr, self.timeout).map_err(StockError::Connect)?;
        let _ = s.set_nodelay(true);
        s.set_write_timeout(Some(self.timeout)).map_err(StockError::Io)?;
        let mut req = serde_json::json!({"id": id, "method": method});
        if let Some(p) = params {
            req["params"] = p.clone();
        }
        (&s).write_all(format!("{req}\r\n").as_bytes()).map_err(StockError::Io)?;
        let mut r = BufReader::new(&s);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(StockError::Timeout);
            }
            s.set_read_timeout(Some(left)).map_err(StockError::Io)?;
            let mut line = Vec::new();
            match (&mut r).take(MAX_STOCK_LINE).read_until(b'\n', &mut line) {
                Ok(0) => return Err(StockError::Closed),
                Ok(_) if !line.ends_with(b"\n") && line.len() as u64 >= MAX_STOCK_LINE => return Err(StockError::Malformed),
                Ok(_) => {}
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Err(StockError::Timeout),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(StockError::Io(e)),
            }
            let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };
            if v.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            return match v.get("code").and_then(Value::as_i64) {
                Some(0) => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                Some(code) => Err(StockError::Code { code, error: v.get("error").and_then(Value::as_str).unwrap_or("").to_owned() }),
                None => Err(StockError::Malformed),
            };
        }
    }
}

#[cfg(test)]
#[path = "stock_tests.rs"]
mod tests;
