// SPDX-License-Identifier: GPL-3.0-or-later
//! The pure layer of the scan responder: line framing, dispatch and the reply bytes. No I/O.
//! Rule numbers (R15 to R20a) are those of `spec/app-scan.md`, "Device-side responder".

use serde_json::{Map, Value};
use std::time::Duration;

/// Largest unterminated line kept; a longer one is dropped up to its next terminator.
pub const MAX_BUFFER: usize = 64 * 1024;
/// R15: lines of four bytes or fewer are ignored.
const MAX_IGNORED_LINE: usize = 4;
/// One reply is one datagram (R18); nothing larger can be sent as one.
pub const MAX_REPLY: usize = 65_507;

/// R15: one line reader shared by every sender, persisting across datagrams. A line ends at any
/// CR or LF byte; datagram boundaries are not line boundaries.
#[derive(Default)]
pub struct LineReader {
    buf: Vec<u8>,
    discarding: bool,
}

impl LineReader {
    pub fn new() -> LineReader {
        LineReader::default()
    }

    /// Append a datagram; return each line it completed (terminator removed).
    pub fn feed(&mut self, datagram: &[u8]) -> Vec<Vec<u8>> {
        let mut lines = Vec::new();
        for &b in datagram {
            if b == b'\r' || b == b'\n' {
                if !self.discarding && self.buf.len() > MAX_IGNORED_LINE {
                    lines.push(std::mem::take(&mut self.buf));
                } else {
                    self.buf.clear();
                }
                self.discarding = false;
            } else if !self.discarding {
                self.buf.push(b);
                if self.buf.len() > MAX_BUFFER {
                    self.buf.clear();
                    self.discarding = true;
                }
            }
        }
        lines
    }
}

#[derive(Debug, PartialEq)]
pub enum ReplyKind {
    Scan,
    /// A dispatcher error (R16): 200 invalid id, 100 invalid request.
    Error(i64),
}

#[derive(Debug, PartialEq)]
pub struct Reply {
    pub id: Value,
    pub kind: ReplyKind,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Silent,
    Reply(Reply),
}

/// R16: dispatch one line. Exact, case-sensitive `scan_iscope` is answered; an unknown method
/// (code 103) is silent, also inside a batch; an empty or all-unknown batch is silent. No `id`
/// is error 200; `id` present with no string `method` is error 100. A line that is not JSON
/// gets no reply (our choice: the app never sends one, and a reply would amplify junk).
pub fn handle_line(line: &[u8]) -> Vec<Outcome> {
    let value: Value = match serde_json::from_slice(line) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    match value {
        Value::Array(items) => items.iter().map(dispatch).collect(),
        other => vec![dispatch(&other)],
    }
}

fn dispatch(req: &Value) -> Outcome {
    let obj = match req.as_object() {
        Some(o) => o,
        None => return error(200),
    };
    let id = match obj.get("id") {
        Some(id) => id.clone(),
        None => return error(200),
    };
    match obj.get("method").and_then(Value::as_str) {
        None => error(100),
        Some("scan_iscope") => Outcome::Reply(Reply { id, kind: ReplyKind::Scan }),
        Some(_) => Outcome::Silent,
    }
}

fn error(code: i64) -> Outcome {
    Outcome::Reply(Reply { id: Value::Null, kind: ReplyKind::Error(code) })
}

/// Every member of `result`, `None` meaning "no source: leave it out" (design §6).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Fields {
    pub sn: Option<String>,
    pub product_model: Option<String>,
    pub can_star_mode_sel_cam: Option<bool>,
    pub ssid: Option<String>,
    pub serc: Option<String>,
    pub bssid: Option<String>,
    pub is_verified: bool,
    pub tcp_client_num: Option<u32>,
    pub password: Option<String>,
    pub connect_lock: Option<bool>,
    pub custom_model: Option<String>,
}

/// The body of one reply datagram: no terminator, LF bytes removed and CR kept (R18). `None`
/// when no datagram should be sent: a scan without `sn` (the app needs it, R8) or an oversized body.
pub fn render(reply: &Reply, fields: &Fields, timestamp: &str) -> Option<Vec<u8>> {
    let mut env = Map::new();
    env.insert("jsonrpc".into(), "2.0".into());
    env.insert("Timestamp".into(), timestamp.into());
    match &reply.kind {
        ReplyKind::Scan => {
            let sn = fields.sn.as_deref().filter(|s| !s.is_empty())?;
            env.insert("method".into(), "scan_iscope".into());
            env.insert("result".into(), Value::Object(result(fields, sn)));
            env.insert("code".into(), 0.into());
        }
        ReplyKind::Error(code) => {
            let text = if *code == 100 { "invalid request" } else { "invalid id" };
            env.insert("error".into(), text.into());
            env.insert("code".into(), (*code).into());
        }
    }
    env.insert("id".into(), reply.id.clone());
    let mut bytes = serde_json::to_vec(&Value::Object(env)).ok()?;
    bytes.retain(|&b| b != b'\n');
    if bytes.len() > MAX_REPLY {
        return None;
    }
    Some(bytes)
}

/// The observed order of the real reply (design §6); `custom_model` has no observed place.
fn result(f: &Fields, sn: &str) -> Map<String, Value> {
    let mut r = Map::new();
    r.insert("sn".into(), sn.into());
    put(&mut r, "product_model", f.product_model.as_deref().map(Value::from));
    put(&mut r, "custom_model", f.custom_model.as_deref().map(Value::from));
    put(&mut r, "can_star_mode_sel_cam", f.can_star_mode_sel_cam.map(Value::from));
    put(&mut r, "ssid", f.ssid.as_deref().map(Value::from));
    put(&mut r, "serc", f.serc.as_deref().map(Value::from));
    put(&mut r, "bssid", f.bssid.as_deref().map(Value::from));
    r.insert("is_verified".into(), f.is_verified.into());
    put(&mut r, "tcp_client_num", f.tcp_client_num.map(Value::from));
    put(&mut r, "password", f.password.as_deref().map(Value::from));
    put(&mut r, "connect_lock", f.connect_lock.map(Value::from));
    r
}

fn put(r: &mut Map<String, Value>, key: &str, v: Option<Value>) {
    if let Some(v) = v {
        r.insert(key.into(), v);
    }
}

/// `Timestamp`: seconds since the daemon started, nine fractional digits.
pub fn format_timestamp(elapsed: Duration) -> String {
    format!("{}.{:09}", elapsed.as_secs(), elapsed.subsec_nanos())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_all(r: &mut LineReader, d: &[u8]) -> Vec<String> {
        r.feed(d).into_iter().map(|l| String::from_utf8_lossy(&l).into_owned()).collect()
    }

    #[test]
    fn lines_split_on_cr_or_lf() {
        for term in ["\r", "\n", "\r\n"] {
            let mut r = LineReader::new();
            assert_eq!(feed_all(&mut r, format!("hello{term}").as_bytes()), vec!["hello"]);
        }
    }

    #[test]
    fn short_lines_ignored() {
        let mut r = LineReader::new();
        assert!(feed_all(&mut r, b"abcd\r\n\r\nab\n").is_empty());
        assert_eq!(feed_all(&mut r, b"abcde\n"), vec!["abcde"]);
    }

    #[test]
    fn reader_state_shared_across_datagrams() {
        let mut r = LineReader::new();
        assert!(feed_all(&mut r, b"{\"id\":7,").is_empty());
        assert_eq!(feed_all(&mut r, b"\"x\":1}\r\n"), vec!["{\"id\":7,\"x\":1}"]);
    }

    #[test]
    fn no_terminator_no_line() {
        let mut r = LineReader::new();
        assert!(feed_all(&mut r, br#"{"id":7,"method":"scan_iscope","params":""}"#).is_empty());
    }

    #[test]
    fn several_lines_one_datagram() {
        let mut r = LineReader::new();
        assert_eq!(feed_all(&mut r, b"first\nsecond\r\nthird\r"), vec!["first", "second", "third"]);
    }

    #[test]
    fn buffer_is_capped() {
        let mut r = LineReader::new();
        let big = vec![b'x'; MAX_BUFFER + 10];
        assert!(r.feed(&big).is_empty());
        // The tail of the oversized line is not mistaken for a new line.
        assert!(feed_all(&mut r, b"tail-of-it\n").is_empty());
        assert_eq!(feed_all(&mut r, b"fresh-line\n"), vec!["fresh-line"]);
    }

    fn req(json: &str) -> Vec<Outcome> {
        handle_line(json.as_bytes())
    }

    #[test]
    fn scan_iscope_replies() {
        let o = req(r#"{"id":7,"method":"scan_iscope","params":""}"#);
        assert_eq!(o, vec![Outcome::Reply(Reply { id: 7.into(), kind: ReplyKind::Scan })]);
    }

    #[test]
    fn unknown_method_is_silent() {
        assert_eq!(req(r#"{"id":1,"method":"get_device_state"}"#), vec![Outcome::Silent]);
    }

    #[test]
    fn method_is_case_sensitive() {
        assert_eq!(req(r#"{"id":1,"method":"Scan_Iscope"}"#), vec![Outcome::Silent]);
    }

    #[test]
    fn batch_mixed_replies_only_for_known() {
        let o = req(r#"[{"id":1,"method":"nope"},{"id":2,"method":"scan_iscope"}]"#);
        let replies: Vec<_> = o.iter().filter(|o| **o != Outcome::Silent).collect();
        assert_eq!(replies.len(), 1);
        assert_eq!(*replies[0], Outcome::Reply(Reply { id: 2.into(), kind: ReplyKind::Scan }));
    }

    #[test]
    fn all_unknown_and_empty_batch_silent() {
        assert!(req(r#"[{"id":1,"method":"a"},{"id":2,"method":"b"}]"#).iter().all(|o| *o == Outcome::Silent));
        assert!(req("[]").is_empty());
    }

    #[test]
    fn missing_id_is_200() {
        assert_eq!(
            req(r#"{"method":"scan_iscope"}"#),
            vec![Outcome::Reply(Reply { id: Value::Null, kind: ReplyKind::Error(200) })]
        );
    }

    #[test]
    fn non_string_method_is_100() {
        for j in [r#"{"id":3}"#, r#"{"id":3,"method":5}"#, r#"{"id":3,"method":null}"#] {
            assert_eq!(
                req(j),
                vec![Outcome::Reply(Reply { id: Value::Null, kind: ReplyKind::Error(100) })],
                "{j}"
            );
        }
    }

    #[test]
    fn not_json_is_silent() {
        assert!(req("this is not json").is_empty());
    }

    fn full() -> Fields {
        Fields {
            sn: Some("SN123456".into()),
            product_model: Some("Seestar S50".into()),
            can_star_mode_sel_cam: Some(false),
            ssid: Some("S50_SN123456".into()),
            serc: Some("WPA-PSK".into()),
            bssid: Some("aa:bb:cc:dd:ee:ff".into()),
            is_verified: true,
            tcp_client_num: Some(0),
            password: Some("0123456789abcdef0123456789abcdef".into()),
            connect_lock: Some(false),
            custom_model: None,
        }
    }

    fn scan7() -> Reply {
        Reply { id: 7.into(), kind: ReplyKind::Scan }
    }

    #[test]
    fn render_matches_wire_order() {
        let got = render(&scan7(), &full(), "1.000000002").unwrap();
        let want = concat!(
            r#"{"jsonrpc":"2.0","Timestamp":"1.000000002","method":"scan_iscope","result":{"#,
            r#""sn":"SN123456","product_model":"Seestar S50","can_star_mode_sel_cam":false,"#,
            r#""ssid":"S50_SN123456","serc":"WPA-PSK","bssid":"aa:bb:cc:dd:ee:ff","#,
            r#""is_verified":true,"tcp_client_num":0,"#,
            r#""password":"0123456789abcdef0123456789abcdef","connect_lock":false},"code":0,"id":7}"#
        );
        assert_eq!(String::from_utf8(got).unwrap(), want);
    }

    #[test]
    fn render_omits_none_fields() {
        let f = Fields { sn: Some("SN1".into()), is_verified: false, ..Fields::default() };
        let got = String::from_utf8(render(&scan7(), &f, "0.000000000").unwrap()).unwrap();
        assert!(got.contains(r#""result":{"sn":"SN1","is_verified":false}"#), "{got}");
    }

    #[test]
    fn render_without_sn_is_none() {
        let mut f = full();
        f.sn = None;
        assert!(render(&scan7(), &f, "0.0").is_none());
        f.sn = Some(String::new());
        assert!(render(&scan7(), &f, "0.0").is_none());
    }

    #[test]
    fn render_has_no_lf_and_no_terminator() {
        let mut f = full();
        f.ssid = Some("a\nb\rc".into());
        let got = render(&scan7(), &f, "0.0").unwrap();
        assert!(!got.contains(&b'\n'));
        assert_eq!(*got.last().unwrap(), b'}');
    }

    #[test]
    fn render_error_replies_have_null_id_and_no_method() {
        let r = Reply { id: Value::Null, kind: ReplyKind::Error(200) };
        let got = String::from_utf8(render(&r, &Fields::default(), "1.0").unwrap()).unwrap();
        assert_eq!(got, r#"{"jsonrpc":"2.0","Timestamp":"1.0","error":"invalid id","code":200,"id":null}"#);
    }

    #[test]
    fn render_echoes_any_id_type() {
        let r = Reply { id: Value::String("abc".into()), kind: ReplyKind::Scan };
        let got = String::from_utf8(render(&r, &full(), "1.0").unwrap()).unwrap();
        assert!(got.ends_with(r#""code":0,"id":"abc"}"#), "{got}");
    }

    #[test]
    fn format_timestamp_nine_digits() {
        assert_eq!(format_timestamp(Duration::new(1, 500_000_000)), "1.500000000");
        assert_eq!(format_timestamp(Duration::new(780, 860_447_050)), "780.860447050");
    }
}
