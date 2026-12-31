// SPDX-License-Identifier: GPL-3.0-or-later
//! One request to a Freestar daemon on its Unix socket (`freestar-opticsd`): a JSON line each way, one connection each.
use crate::alpaca::{Error, Reply, NOT_CONNECTED};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(3);

pub fn call(socket: &Path, method: &str, params: Value) -> Reply {
    let exchange = || -> Option<Value> {
        let mut s = UnixStream::connect(socket).ok()?;
        s.set_read_timeout(Some(WAIT)).ok()?;
        s.set_write_timeout(Some(WAIT)).ok()?;
        writeln!(s, "{}", json!({"id": 1, "method": method, "params": params})).ok()?;
        let mut line = String::new();
        BufReader::new(s.take(1 << 16)).read_line(&mut line).ok()?;
        serde_json::from_str(line.trim()).ok()
    };
    crate::guider::result(exchange().ok_or_else(|| Error(NOT_CONNECTED, "the daemon does not answer".into()))?)
}
