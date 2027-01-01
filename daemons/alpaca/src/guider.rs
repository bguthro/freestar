// SPDX-License-Identifier: GPL-3.0-or-later
//! A client of the guider's 4400: one connection, kept, because the guider ties an axis rate to the connection that set it.
use crate::alpaca::{Error, Reply, INVALID_OPERATION, INVALID_VALUE, NOT_CONNECTED, NOT_IMPLEMENTED};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(5);
const MAX_LINE: u64 = 1 << 16;

pub struct Guider {
    addr: SocketAddr,
    /// What is on the other end, for the error when it says nothing.
    name: &'static str,
    link: Mutex<Option<(BufReader<TcpStream>, u64)>>,
    /// When a call last got no answer: calls that were already waiting then give up with it, instead of `WAIT` each.
    silent: Mutex<Option<Instant>>,
}

impl Guider {
    pub fn new(addr: SocketAddr) -> Guider {
        Guider { addr, name: "guider", link: Mutex::new(None), silent: Mutex::new(None) }
    }

    /// Stock's imager, which speaks the same lines.
    pub fn imager(addr: SocketAddr) -> Guider {
        Guider { name: "imager", ..Guider::new(addr) }
    }

    /// The method's result, or the Alpaca error its refusal stands for. A lost connection is reopened on the next call.
    pub fn call(&self, method: &str, params: Value) -> Reply {
        let unanswered = || Error(NOT_CONNECTED, format!("the {} does not answer", self.name));
        let asked = Instant::now();
        let mut link = self.link.lock().unwrap_or_else(|e| e.into_inner());
        if self.silent.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t > asked) {
            return Err(unanswered());
        }
        let kept = link.is_some();
        let mut reply = self.exchange(&mut link, method, params.clone());
        if reply.is_none() {
            *link = None;
            // a kept connection may be from before a guider restart; only a read is safe to ask twice
            if kept && (method.starts_with("scope_get") || method == "scope_is_moving") {
                reply = self.exchange(&mut link, method, params);
                if reply.is_none() {
                    *link = None;
                }
            }
        }
        if reply.is_none() {
            *self.silent.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
        let reply = reply.ok_or_else(unanswered)?;
        result(reply)
    }

    fn exchange(&self, link: &mut Option<(BufReader<TcpStream>, u64)>, method: &str, params: Value) -> Option<Value> {
        if link.is_none() {
            let s = TcpStream::connect_timeout(&self.addr, WAIT).ok()?;
            s.set_write_timeout(Some(WAIT)).ok()?;
            *link = Some((BufReader::new(s), 0));
        }
        let (input, id) = link.as_mut()?;
        *id += 1;
        let mut request = json!({"id": *id, "method": method});
        if !params.is_null() {
            request["params"] = params;
        }
        write!(input.get_ref(), "{request}\r\n").ok()?;
        let started = Instant::now();
        loop {
            let left = WAIT.checked_sub(started.elapsed()).filter(|d| !d.is_zero())?;
            input.get_ref().set_read_timeout(Some(left)).ok()?;
            let mut line = String::new();
            if input.by_ref().take(MAX_LINE).read_line(&mut line).ok()? == 0 {
                return None;
            }
            let v: Value = serde_json::from_str(line.trim()).ok()?;
            // events come on the same connection; a dispatcher error has a null id
            if v.get("code").is_some() && (v["id"] == *id || v["id"].is_null()) {
                return Some(v);
            }
        }
    }
}

/// A daemon's reply as the Alpaca result or error it stands for.
pub(crate) fn result(reply: Value) -> Reply {
    let code = reply["code"].as_i64().unwrap_or(-1);
    if code == 0 {
        return Ok(reply["result"].clone());
    }
    let number = match code {
        103 => NOT_IMPLEMENTED,
        104 | 108 | 204 | 209 => INVALID_VALUE,
        315 => NOT_CONNECTED,
        _ => INVALID_OPERATION,
    };
    Err(Error(number, format!("{} ({code})", reply["error"].as_str().unwrap_or("refused"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_that_were_waiting_behind_a_silent_guider_fail_with_it() {
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let guider = std::sync::Arc::new(Guider::new(silent.local_addr().unwrap()));
        let started = Instant::now();
        let calls: Vec<_> = (0..4).map(|_| {
            let g = guider.clone();
            std::thread::spawn(move || g.call("scope_park", Value::Null).is_err())
        }).collect();
        assert!(calls.into_iter().all(|c| c.join().unwrap()));
        assert!(started.elapsed() < WAIT * 2, "{:?}", started.elapsed());
    }
}
