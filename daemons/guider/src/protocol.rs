// SPDX-License-Identifier: GPL-3.0-or-later
//! Framing and reply text for the 4400 JSON protocol, exactly as observed on a stock guider
//! (`docs/validation/guider-reference.md`): one line per message, ending `\r\n`; replies carry
//! `jsonrpc`, `Timestamp`, `method`, `result` or `error`, `code`, `id` in that order; events carry no `jsonrpc`.
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Instant;

/// A request line longer than this is dropped and answered with a parse failure.
pub const MAX_LINE: usize = 64 * 1024;

#[derive(Debug, PartialEq)]
pub struct Request {
    pub method: String,
    pub id: Value,
    pub params: Value,
}

/// A dispatcher error (spec `errors.md` R5): the reply has `id` null and no `method` member.
#[derive(Debug, PartialEq)]
pub enum ProtoError {
    /// 101: not valid JSON (the text is the parser's message), or an oversize line.
    Parse(String),
    /// 100: `id` present but no string `method`.
    InvalidRequest,
    /// 200: no `id`, or an empty request.
    InvalidId,
}

pub fn parse_line(line: &[u8]) -> Result<Request, ProtoError> {
    let v: Value = serde_json::from_slice(line).map_err(|e| ProtoError::Parse(e.to_string()))?;
    let Some(obj) = v.as_object() else { return Err(ProtoError::InvalidId) };
    let Some(id) = obj.get("id") else { return Err(ProtoError::InvalidId) };
    let Some(method) = obj.get("method").and_then(|m| m.as_str()) else { return Err(ProtoError::InvalidRequest) };
    Ok(Request { method: method.to_owned(), id: id.clone(), params: obj.get("params").cloned().unwrap_or(Value::Null) })
}

/// `<seconds>.<nine digits>` from a monotonic clock, like the stock guider's. Seconds start at the system uptime
/// when the process first asks, then advance with `Instant`.
pub fn timestamp() -> String {
    static BASE: OnceLock<(Instant, f64)> = OnceLock::new();
    let (t0, up) = BASE.get_or_init(|| {
        let up = std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| s.split_whitespace().next().and_then(|x| x.parse::<f64>().ok()))
            .unwrap_or(0.0);
        (Instant::now(), up)
    });
    let e = t0.elapsed();
    let whole = up.floor() as u64 + e.as_secs();
    let nanos = (((up - up.floor()) * 1e9) as u32 + e.subsec_nanos()) as u64;
    format!("{}.{:09}", whole + nanos / 1_000_000_000, nanos % 1_000_000_000)
}

fn json_str(s: &str) -> String {
    Value::String(s.to_owned()).to_string()
}

/// A success reply. `result_json` is raw JSON text (so numbers keep their formatting).
pub fn reply_ok(method: &str, id: &Value, result_json: &str) -> String {
    reply_ok_with(method, id, result_json, &[])
}

/// A success reply with extra `(name, raw JSON)` members after `code`, as `scope_get_track_state` sends them.
pub fn reply_ok_with(method: &str, id: &Value, result_json: &str, extra: &[(String, String)]) -> String {
    let mut tail = String::new();
    for (k, v) in extra {
        tail.push_str(&format!(",{}:{}", json_str(k), v));
    }
    format!(
        "{{\"jsonrpc\":\"2.0\",\"Timestamp\":\"{}\",\"method\":{},\"result\":{},\"code\":0{},\"id\":{}}}\r\n",
        timestamp(),
        json_str(method),
        result_json,
        tail,
        id
    )
}

pub fn reply_err(method: &str, id: &Value, code: i64, text: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"Timestamp\":\"{}\",\"method\":{},\"error\":{},\"code\":{},\"id\":{}}}\r\n",
        timestamp(),
        json_str(method),
        json_str(text),
        code,
        id
    )
}

/// The reply to a line the dispatcher rejects: `id` null, no `method`.
pub fn dispatcher_error(e: &ProtoError) -> String {
    let (code, text) = match e {
        ProtoError::Parse(t) => (101, t.as_str()),
        ProtoError::InvalidRequest => (100, "invalid request"),
        ProtoError::InvalidId => (200, "invalid id"),
    };
    format!("{{\"jsonrpc\":\"2.0\",\"Timestamp\":\"{}\",\"error\":{},\"code\":{},\"id\":null}}\r\n", timestamp(), json_str(text), code)
}

/// An event line; `members` are `(name, raw JSON)` pairs written after `Timestamp` in the given order.
pub fn event(name: &str, members: &[(&str, &str)]) -> String {
    let mut s = format!("{{\"Event\":{},\"Timestamp\":\"{}\"", json_str(name), timestamp());
    for (k, v) in members {
        s.push_str(&format!(",{}:{}", json_str(k), v));
    }
    s.push_str("}\r\n");
    s
}

/// An event line from an event the `freestar-events` crate built: `Event`, a fresh `Timestamp`, then the other members in the
/// order the constructor gave them.
pub fn event_value(ev: &serde_json::Value) -> String {
    let mut s = format!("{{\"Event\":{},\"Timestamp\":\"{}\"", json_str(ev["Event"].as_str().unwrap_or_default()), timestamp());
    for (k, v) in ev.as_object().into_iter().flatten().filter(|(k, _)| *k != "Event") {
        s.push_str(&format!(",{}:{}", json_str(k), v));
    }
    s.push_str("}\r\n");
    s
}

/// One framed input line.
#[derive(Debug, PartialEq)]
pub enum Line {
    Ok(Vec<u8>),
    Oversize,
}

/// Splits a byte stream into request lines: a line ends at any CR or LF; lines of 4 bytes or fewer are ignored
/// (spec `ports.md`); a line over `MAX_LINE` is reported once as `Oversize` and its remainder skipped.
#[derive(Default)]
pub struct LineReader {
    buf: Vec<u8>,
    skipping: bool,
}

impl LineReader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Line> {
        let mut out = Vec::new();
        for &b in bytes {
            if b == b'\r' || b == b'\n' {
                if self.skipping {
                    self.skipping = false;
                } else if self.buf.len() > 4 {
                    out.push(Line::Ok(std::mem::take(&mut self.buf)));
                }
                self.buf.clear();
            } else if !self.skipping {
                if self.buf.len() >= MAX_LINE {
                    self.buf.clear();
                    self.skipping = true;
                    out.push(Line::Oversize);
                } else {
                    self.buf.push(b);
                }
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
