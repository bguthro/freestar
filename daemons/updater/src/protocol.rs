// SPDX-License-Identifier: GPL-3.0-or-later
//! The updater's wire protocol on TCP 4350, from seestar-spec `spec/updater/index.md`
//! (rule numbers in comments are that chapter's). Pure: no sockets, no clock
//! except `timestamp()`.
use serde_json::{json, Map, Value};

/// R1: one JSON text per line; a line longer than this is not read (the server closes).
pub const MAX_LINE: usize = 64 * 1024;
/// The gate's package cap (`os/update/freestar_update/gate.py`): 400 MiB root + 16 MiB.
pub const MAX_PACKAGE: u64 = 416 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub struct Request {
    pub id: Value,
    pub method: String,
    pub params: Option<Value>,
}

#[derive(Debug, PartialEq)]
pub enum Parsed {
    Request(Request),
    /// No usable `method` (spec: error 100); `id` is the request's, or null.
    Invalid { id: Value },
}

#[derive(Debug, PartialEq)]
pub struct ProtoError {
    pub code: i64,
    pub text: String,
}

impl ProtoError {
    fn new(code: i64, text: &str) -> Self {
        ProtoError { code, text: text.to_string() }
    }
}

#[derive(Debug, PartialEq)]
pub struct BeginRecv {
    pub file_name: String,
    pub file_len: u64,
    pub md5: String,
    pub run_update: bool,
}

pub fn parse_line(line: &[u8]) -> Parsed {
    if line.len() > MAX_LINE {
        return Parsed::Invalid { id: Value::Null };
    }
    let Ok(Value::Object(mut o)) = serde_json::from_slice::<Value>(line) else {
        return Parsed::Invalid { id: Value::Null };
    };
    let id = o.get("id").cloned().unwrap_or(Value::Null);
    match o.remove("method") {
        // Spec: a request without a usable `method` gets 100.
        Some(Value::String(method)) => Parsed::Request(Request { id, method, params: o.remove("params") }),
        _ => Parsed::Invalid { id },
    }
}

/// R5a/R5a1: an object, or a one-element array holding it; members typed strictly.
pub fn parse_begin_recv(params: Option<&Value>) -> Result<BeginRecv, ProtoError> {
    let expected = || ProtoError::new(1, "expected param");
    let p = params.ok_or_else(|| ProtoError::new(107, "invalid params"))?;
    let obj = match p {
        Value::Array(a) if a.len() == 1 => &a[0],
        other => other,
    };
    let Value::Object(o) = obj else {
        return Err(ProtoError::new(107, "invalid params"));
    };
    let file_name = o.get("file_name").and_then(Value::as_str).ok_or_else(expected)?;
    let md5 = o.get("md5").and_then(Value::as_str).ok_or_else(expected)?;
    // A float or a string never counts as an integer (R5a1); 0 or empty is "expected param".
    let file_len = o.get("file_len").and_then(Value::as_u64).filter(|n| *n > 0).ok_or_else(expected)?;
    if file_name.is_empty() {
        return Err(expected());
    }
    // R5a: letters, digits, `-` and `_` only, at most 255 bytes (so no dot, slash or "..").
    let name_ok = file_name.len() <= 255
        && file_name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !name_ok {
        return Err(ProtoError::new(102, "invalid file_name"));
    }
    // Ours, stricter than the spec allows: never accept more than the gate would.
    if file_len > MAX_PACKAGE {
        return Err(ProtoError::new(102, "file_len too large"));
    }
    // R5a1: only the JSON literals true/false set run_update; anything else leaves it false.
    let run_update = o.get("run_update").and_then(Value::as_bool).unwrap_or(false);
    Ok(BeginRecv { file_name: file_name.to_string(), file_len, md5: md5.to_string(), run_update })
}

/// `<seconds>.<nanoseconds, nine digits>` (the spec's examples are strings of this form).
pub fn timestamp() -> String {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}.{:09}", d.as_secs(), d.subsec_nanos())
}

fn line(m: Map<String, Value>) -> String {
    let mut s = Value::Object(m).to_string();
    s.push_str("\r\n"); // R1: device lines end CRLF
    s
}

/// R2: exactly `Event`, `Timestamp` and `name`.
pub fn greeting(ts: &str) -> String {
    let mut m = Map::new();
    m.insert("Event".into(), json!("Version"));
    m.insert("Timestamp".into(), json!(ts));
    m.insert("name".into(), json!("ASI AIR updater"));
    line(m)
}

/// Success envelope: jsonrpc, Timestamp, method, result, code, id (catalog ReplySuccess).
pub fn reply_ok(method: &str, id: &Value, result: Value, ts: &str) -> String {
    let mut m = Map::new();
    m.insert("jsonrpc".into(), json!("2.0"));
    m.insert("Timestamp".into(), json!(ts));
    m.insert("method".into(), json!(method));
    m.insert("result".into(), result);
    m.insert("code".into(), json!(0));
    m.insert("id".into(), id.clone());
    line(m)
}

/// Failure envelope: `error` is a flat string; no `result` (catalog ReplyError).
pub fn reply_err(method: Option<&str>, id: &Value, e: &ProtoError, ts: &str) -> String {
    let mut m = Map::new();
    m.insert("jsonrpc".into(), json!("2.0"));
    m.insert("Timestamp".into(), json!(ts));
    if let Some(method) = method {
        m.insert("method".into(), json!(method));
    }
    m.insert("error".into(), json!(e.text));
    m.insert("code".into(), json!(e.code));
    m.insert("id".into(), id.clone());
    line(m)
}

/// An event line: `Event`, `Timestamp`, the members, then an empty `route`.
pub fn event(name: &str, members: Map<String, Value>, ts: &str) -> String {
    let mut m = Map::new();
    m.insert("Event".into(), json!(name));
    m.insert("Timestamp".into(), json!(ts));
    m.extend(members);
    m.insert("route".into(), json!([]));
    line(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(s: &str) -> Request {
        match parse_line(s.as_bytes()) {
            Parsed::Request(r) => r,
            p => panic!("not a request: {p:?}"),
        }
    }

    #[test]
    fn greeting_is_the_r2_line() {
        assert_eq!(
            greeting("1234.123456789"),
            "{\"Event\":\"Version\",\"Timestamp\":\"1234.123456789\",\"name\":\"ASI AIR updater\"}\r\n"
        );
    }

    #[test]
    fn timestamp_is_seconds_dot_nine_digits() {
        let t = timestamp();
        let (s, n) = t.split_once('.').unwrap();
        assert!(s.parse::<u64>().is_ok());
        assert_eq!(n.len(), 9);
        assert!(n.chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn ok_reply_uses_the_envelope_order() {
        let r = reply_ok("test_connection", &json!(7), json!("server connected!"), "1.000000000");
        assert_eq!(
            r,
            "{\"jsonrpc\":\"2.0\",\"Timestamp\":\"1.000000000\",\"method\":\"test_connection\",\"result\":\"server connected!\",\"code\":0,\"id\":7}\r\n"
        );
    }

    #[test]
    fn error_reply_is_flat() {
        let e = ProtoError { code: 103, text: "method not found".into() };
        let r = reply_err(Some("nope"), &json!("a"), &e, "1.000000000");
        let v: Value = serde_json::from_str(r.trim_end()).unwrap();
        assert_eq!(v["error"], "method not found");
        assert_eq!(v["code"], 103);
        assert_eq!(v["id"], "a");
        assert_eq!(v["method"], "nope");
        assert!(v.get("result").is_none());
        let r = reply_err(None, &Value::Null, &e, "1.000000000");
        let v: Value = serde_json::from_str(r.trim_end()).unwrap();
        assert!(v.get("method").is_none() && v["id"].is_null());
    }

    #[test]
    fn event_ends_with_an_empty_route() {
        let mut m = Map::new();
        m.insert("state".into(), json!("complete"));
        let e = event("Receive", m, "2.000000000");
        assert_eq!(
            e,
            "{\"Event\":\"Receive\",\"Timestamp\":\"2.000000000\",\"state\":\"complete\",\"route\":[]}\r\n"
        );
    }

    #[test]
    fn parse_line_reads_a_request() {
        let r = req("{\"id\":100,\"method\":\"begin_recv\",\"params\":[{}]}\n");
        assert_eq!(r.id, json!(100));
        assert_eq!(r.method, "begin_recv");
        assert!(r.params.is_some());
        let r = req("{\"id\":1,\"method\":\"test_connection\"}\r\n");
        assert_eq!(r.method, "test_connection");
        assert!(r.params.is_none());
    }

    #[test]
    fn a_line_without_a_usable_method_is_invalid_100() {
        for line in ["{}", "not json", "[]", "{\"id\":5}", "{\"id\":5,\"method\":3}", ""] {
            assert!(matches!(parse_line(line.as_bytes()), Parsed::Invalid { .. }), "{line}");
        }
        match parse_line(b"{\"id\":5}") {
            Parsed::Invalid { id } => assert_eq!(id, json!(5)),
            _ => panic!(),
        }
        match parse_line(b"junk") {
            Parsed::Invalid { id } => assert!(id.is_null()),
            _ => panic!(),
        }
    }

    #[test]
    fn an_over_long_line_is_invalid() {
        let mut l = b"{\"id\":1,\"method\":\"".to_vec();
        l.extend(std::iter::repeat(b'a').take(MAX_LINE));
        l.extend(b"\"}");
        assert!(matches!(parse_line(&l), Parsed::Invalid { .. }));
    }

    fn d(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn begin_recv_accepts_object_and_one_element_array() {
        let o = d("{\"file_name\":\"air\",\"run_update\":true,\"file_len\":10,\"md5\":\"abc\"}");
        let want = BeginRecv { file_name: "air".into(), file_len: 10, md5: "abc".into(), run_update: true };
        assert_eq!(parse_begin_recv(Some(&o)).unwrap(), want);
        let a = Value::Array(vec![o]);
        assert_eq!(parse_begin_recv(Some(&a)).unwrap(), want);
    }

    fn code(p: Value) -> i64 {
        parse_begin_recv(Some(&p)).unwrap_err().code
    }

    #[test]
    fn begin_recv_rejects_bad_params_with_the_spec_codes() {
        assert_eq!(parse_begin_recv(None).unwrap_err().code, 107); // R5a1
        assert_eq!(code(d("5")), 107);
        // R5a1: float, string and zero file_len, empty file_name: error 1.
        assert_eq!(code(d("{\"file_name\":\"a\",\"run_update\":true,\"file_len\":1.5,\"md5\":\"x\"}")), 1);
        assert_eq!(code(d("{\"file_name\":\"a\",\"run_update\":true,\"file_len\":\"7\",\"md5\":\"x\"}")), 1);
        assert_eq!(code(d("{\"file_name\":\"a\",\"run_update\":true,\"file_len\":0,\"md5\":\"x\"}")), 1);
        assert_eq!(code(d("{\"file_name\":\"\",\"run_update\":true,\"file_len\":9,\"md5\":\"x\"}")), 1);
        assert_eq!(code(d("{\"run_update\":true,\"file_len\":9,\"md5\":\"x\"}")), 1);
        assert_eq!(code(d("{\"file_name\":\"a\",\"run_update\":true,\"file_len\":9}")), 1);
        let e = parse_begin_recv(Some(&d("{\"file_name\":\"a\",\"run_update\":true,\"file_len\":0,\"md5\":\"x\"}"))).unwrap_err();
        assert_eq!(e.text, "expected param");
    }

    #[test]
    fn begin_recv_file_name_rules_give_102() {
        let name = |n: &str| code(json!({"file_name": n, "run_update": true, "file_len": 9, "md5": "x"}));
        for bad in [".hidden", "a..b", "../x", "a/b", "a b", "naïve"] {
            assert_eq!(name(bad), 102, "{bad}");
        }
        assert_eq!(name(&"a".repeat(256)), 102);
        assert!(parse_begin_recv(Some(&json!({"file_name": "a".repeat(255), "run_update": false, "file_len": 9, "md5": "x"}))).is_ok());
        assert!(parse_begin_recv(Some(&json!({"file_name": "Air_2-x", "run_update": false, "file_len": 9, "md5": "x"}))).is_ok());
    }

    #[test]
    fn begin_recv_caps_file_len_at_the_gate_limit() {
        let p = |n: u64| json!({"file_name": "air", "run_update": true, "file_len": n, "md5": "x"});
        assert!(parse_begin_recv(Some(&p(MAX_PACKAGE))).is_ok());
        assert_eq!(code(p(MAX_PACKAGE + 1)), 102);
    }

    #[test]
    fn run_update_is_only_a_json_boolean() {
        let p = |v: Value| parse_begin_recv(Some(&json!({"file_name": "a", "run_update": v, "file_len": 9, "md5": "x"})));
        assert!(p(json!(true)).unwrap().run_update);
        assert!(!p(json!(false)).unwrap().run_update);
        assert!(!p(json!(1)).unwrap().run_update); // R5a1: a numeric 1 is not accepted
        assert!(!p(json!("true")).unwrap().run_update);
    }
}
