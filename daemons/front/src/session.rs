// SPDX-License-Identifier: GPL-3.0-or-later
//! One client's session on the front, without sockets: the signed handshake answered locally, then `rpc1` records
//! opened toward the stock imager and sealed back. Wire rules: seestar-spec `spec/control/secure-communication.md`
//! (R9 to R16 for the handshake, R33 to R41 for the gate, the plaintext allowlist and direction coverage).
//!
//! The network layer feeds each line (without its CRLF) to `from_client` or `from_upstream` and carries out the
//! returned `Out`s in order, adding `\r\n` to each line. Nothing here logs; `Close` reasons are static text that never
//! holds request or reply bodies.
use rsa::RsaPublicKey;
use seestar_crypto::{new_challenge, signature_ok, wrap_envelope, Envelope, RecordError, Role, Session, PLAINTEXT_METHODS};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

/// What to do with a line.
#[derive(Debug, PartialEq)]
pub enum Out {
    /// Send this line to the client.
    ToClient(String),
    /// Send this plain JSON line to the stock imager.
    ToUpstream(String),
    /// Close the client connection; the reason is for the log.
    Close(&'static str),
}

/// Plaintext request ids whose replies go back plain; the oldest is forgotten past this many.
const MAX_AWAITING: usize = 64;

enum State {
    /// No session yet; `challenge` is the one `get_verify_str` issued, good for one `verify_client` attempt.
    Unverified { challenge: Option<String> },
    /// Verified, with the connection's rpc1 session.
    Armed(Box<Session>),
}

/// The handshake and record state of one client connection.
pub struct ClientSession {
    key: Arc<RsaPublicKey>,
    state: State,
    /// Serialized id and method of requests forwarded in plaintext, whose replies keep that format (R39).
    awaiting: VecDeque<(String, String)>,
    #[cfg(test)]
    fixed: Option<(String, [u8; 48])>,
}

fn method_of(v: &Value) -> Option<&str> {
    v.as_object()?.get("method")?.as_str()
}

fn is_handshake(m: &str) -> bool {
    m == "get_verify_str" || m == "verify_client"
}

/// True for an event an unverified client may receive: an object with an `Event` member and no `id`, other than the
/// `Version` greeting, which describes the imager's view of the front's loopback connection (`is_verified` true), not
/// the outside client's (clients must not wait for it, spec `session-handshake.md` R5).
fn is_broadcast(v: &Value) -> bool {
    v.as_object().is_some_and(|o| o.contains_key("Event") && !o.contains_key("id"))
        && v.get("Event").and_then(Value::as_str) != Some("Version")
}

/// The elements of a request or reply line: the object itself, or an array's members. None for anything else.
fn elements(v: &Value) -> Option<Vec<&Value>> {
    match v {
        Value::Array(a) => Some(a.iter().collect()),
        Value::Object(_) => Some(vec![v]),
        _ => None,
    }
}

/// Reads a request line only to see whether an object (the line itself, or a batch element) repeats `method` or `id`:
/// serde_json's `Value` keeps the last of two equal keys, but the imager may act on the first (R34 rejects these).
struct KeyCheck {
    top: bool,
}

impl<'de> serde::de::DeserializeSeed<'de> for KeyCheck {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for KeyCheck {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a JSON value")
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let (mut method, mut id) = (false, false);
        while let Some(k) = map.next_key::<String>()? {
            let seen = match k.as_str() {
                "method" => &mut method,
                "id" => &mut id,
                _ => &mut false,
            };
            if std::mem::replace(seen, true) {
                return Err(serde::de::Error::custom("duplicated key"));
            }
            map.next_value::<serde::de::IgnoredAny>()?;
        }
        Ok(())
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        if self.top {
            while seq.next_element_seed(KeyCheck { top: false })?.is_some() {}
        } else {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
        }
        Ok(())
    }
    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }
}

/// True if no request object in `text` repeats `method` or `id`.
fn no_duplicate_keys(text: &str) -> bool {
    use serde::de::DeserializeSeed;
    let mut d = serde_json::Deserializer::from_str(text);
    KeyCheck { top: true }.deserialize(&mut d).and_then(|_| d.end()).is_ok()
}

/// `text` as one line toward the imager: trailing line breaks dropped, and JSON spread over several lines re-written
/// compactly so it cannot be read as more than one request. None if it is empty or not one JSON value over lines.
fn one_line(text: &str) -> Option<Cow<'_, str>> {
    let t = text.trim_end_matches(['\r', '\n']);
    if t.is_empty() {
        return None;
    }
    if !t.contains(['\r', '\n']) {
        return Some(Cow::Borrowed(t));
    }
    serde_json::from_str::<Value>(t).ok().map(|v| Cow::Owned(v.to_string()))
}

/// The close reason for request text serde_json cannot parse (the text itself is never logged).
const UNPARSABLE: &str = "unparsable request";

fn record_reason(e: RecordError) -> &'static str {
    match e {
        RecordError::NotRecord => "bad record: NotRecord",
        RecordError::BadBase64 => "bad record: BadBase64",
        RecordError::Size => "bad record: Size",
        RecordError::WrongSession => "bad record: WrongSession",
        RecordError::BadNonce => "bad record: BadNonce",
        RecordError::Replay => "bad record: Replay",
        RecordError::Tag => "bad record: Tag",
        RecordError::Nul => "bad record: Nul",
        RecordError::Utf8 => "bad record: Utf8",
    }
}

/// The stock `Timestamp`: seconds since boot with nine decimals, as the guider writes it.
pub(crate) fn timestamp() -> String {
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

fn reply_ok(method: &str, id: &Value, result: &Value) -> Vec<Out> {
    vec![Out::ToClient(format!(
        "{{\"jsonrpc\":\"2.0\",\"Timestamp\":\"{}\",\"method\":{},\"result\":{},\"code\":0,\"id\":{}}}",
        timestamp(),
        json_str(method),
        result,
        id
    ))]
}

/// A reply in the stock error shape.
pub(crate) fn error_line(method: &str, id: &Value, code: i64, text: &str) -> String {
    error_body(Some(method), id, code, text)
}

/// A reply in the stock error shape; without a method (a request that named none), the `method` member is left out.
pub(crate) fn error_body(method: Option<&str>, id: &Value, code: i64, text: &str) -> String {
    let method = method.map(|m| format!("\"method\":{},", json_str(m))).unwrap_or_default();
    format!(
        "{{\"jsonrpc\":\"2.0\",\"Timestamp\":\"{}\",{method}\"error\":{},\"code\":{},\"id\":{}}}",
        timestamp(),
        json_str(text),
        code,
        id
    )
}

fn reply_err(method: &str, id: &Value, code: i64, text: &str) -> Vec<Out> {
    vec![Out::ToClient(error_line(method, id, code, text))]
}

impl ClientSession {
    pub fn new(key: Arc<RsaPublicKey>) -> Self {
        ClientSession {
            key,
            state: State::Unverified { challenge: None },
            awaiting: VecDeque::new(),
            #[cfg(test)]
            fixed: None,
        }
    }

    /// A session that issues `challenge` and wraps `secret` instead of drawing them at random.
    #[cfg(test)]
    pub(crate) fn with_fixed(key: Arc<RsaPublicKey>, challenge: &str, secret: [u8; 48]) -> Self {
        ClientSession { fixed: Some((challenge.to_owned(), secret)), ..ClientSession::new(key) }
    }

    /// True once `verify_client` has succeeded and the rpc1 session is armed.
    pub fn verified(&self) -> bool {
        matches!(self.state, State::Armed(_))
    }

    fn make_challenge(&self) -> Option<String> {
        #[cfg(test)]
        if let Some((c, _)) = &self.fixed {
            return Some(c.clone());
        }
        new_challenge()
    }

    fn make_envelope(&self, challenge: &str) -> Option<Envelope> {
        #[cfg(test)]
        if let Some((_, s)) = &self.fixed {
            return seestar_crypto::wrap_envelope_with(&self.key, challenge, *s);
        }
        wrap_envelope(&self.key, challenge)
    }

    /// One line from the client.
    pub fn from_client(&mut self, line: &str) -> Vec<Out> {
        let line = line.trim_end_matches(['\r', '\n']);
        // stock ignores a blank line: no reply, and the connection stays
        if line.trim().is_empty() {
            return vec![];
        }
        if line.starts_with("rpc1:") {
            let State::Armed(session) = &mut self.state else {
                return vec![Out::Close("record before verification")];
            };
            return match session.open(line) {
                Ok(text) => self.sealed_request(&text),
                Err(e) => vec![Out::Close(record_reason(e))],
            };
        }
        self.plain_request(line)
    }

    /// The text of a record the client sealed: the handshake is answered here, anything else goes to the imager.
    fn sealed_request(&mut self, text: &str) -> Vec<Out> {
        let Some(text) = one_line(text) else {
            return vec![Out::Close("record is not one request line")];
        };
        // fail closed: every check below, and the router's refuse filter, needs the parse, and a parser more lenient
        // than serde_json (stock's accepts nesting past its depth limit of 128) must never see text that skipped them
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            return vec![Out::Close(UNPARSABLE)];
        };
        if !no_duplicate_keys(&text) {
            return vec![Out::Close("duplicated method or id")];
        }
        if method_of(&v).is_some_and(is_handshake) {
            return self.handshake(&v);
        }
        if let Value::Array(a) = &v {
            if a.iter().any(|e| method_of(e).is_some_and(is_handshake)) {
                return vec![Out::Close("handshake method in a batch")];
            }
        }
        // a sealed request's reply is sealed (R39), even if a plaintext request with the same id is still awaited
        for id in elements(&v).unwrap_or_default().iter().filter_map(|e| e.get("id")).map(Value::to_string) {
            self.awaiting.retain(|(a, _)| *a != id);
        }
        vec![Out::ToUpstream(text.into_owned())]
    }

    /// A plaintext line. Unverified, only `test_connection` reaches the imager and other requests are dropped; armed,
    /// only R34's allowlist is accepted, alone or in a non-empty batch, and anything else closes (R35). A line that does
    /// not parse closes in either state, as a sealed one does.
    fn plain_request(&mut self, line: &str) -> Vec<Out> {
        let armed = self.verified();
        let refuse = || if armed { vec![Out::Close("plaintext request not allowed")] } else { vec![] };
        let Ok(v) = serde_json::from_str::<Value>(line) else { return vec![Out::Close(UNPARSABLE)] };
        if !no_duplicate_keys(line) {
            return refuse();
        }
        if method_of(&v).is_some_and(is_handshake) {
            return self.handshake(&v);
        }
        let Some(elems) = elements(&v).filter(|e| !e.is_empty()) else { return refuse() };
        let allowed = |m: &str| if armed { PLAINTEXT_METHODS.contains(&m) && !is_handshake(m) } else { m == "test_connection" };
        if !elems.iter().all(|e| method_of(e).is_some_and(allowed)) {
            return refuse();
        }
        for e in &elems {
            match (e.get("id"), method_of(e)) {
                (None | Some(Value::Null), _) | (_, None) => {}
                (Some(id), Some(m)) => {
                    if self.awaiting.len() == MAX_AWAITING {
                        self.awaiting.pop_front();
                    }
                    self.awaiting.push_back((id.to_string(), m.to_owned()));
                }
            }
        }
        // the imager gets exactly what was checked, written compactly on one line
        vec![Out::ToUpstream(v.to_string())]
    }

    /// `get_verify_str` or `verify_client`, answered in plaintext (R39) whatever format it arrived in.
    fn handshake(&mut self, req: &Value) -> Vec<Out> {
        let method = method_of(req).unwrap_or_default();
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        if method == "get_verify_str" {
            // resets the socket: the session is dropped and the stored challenge replaced (R10)
            self.state = State::Unverified { challenge: None };
            let Some(c) = self.make_challenge() else { return reply_err(method, &id, 207, "no random source") };
            self.state = State::Unverified { challenge: Some(c.clone()) };
            return reply_ok(method, &id, &serde_json::json!({ "str": c }));
        }
        let params = req.get("params").and_then(Value::as_object);
        let (Some(sign), Some(data)) = (
            params.and_then(|p| p.get("sign")).and_then(Value::as_str),
            params.and_then(|p| p.get("data")).and_then(Value::as_str),
        ) else {
            return reply_err(method, &id, 105, "sign and data must be strings");
        };
        // a well-typed attempt drops the session and the challenge before it checks anything (R10, R44)
        let issued = match std::mem::replace(&mut self.state, State::Unverified { challenge: None }) {
            State::Unverified { challenge } => challenge,
            State::Armed(_) => None,
        };
        if issued.as_deref() != Some(data) || !signature_ok(&self.key, data, sign) {
            return reply_err(method, &id, 207, "verify failed");
        }
        let Some(envelope) = self.make_envelope(data) else { return reply_err(method, &id, 207, "no random source") };
        self.state = State::Armed(Box::new(Session::new(&envelope.secret, Role::Device)));
        reply_ok(method, &id, &serde_json::json!({ "key_envelope": envelope.json }))
    }

    /// True if `v` is a reply to requests forwarded in plaintext: every element carries an awaited id and the same
    /// `method` as that request (a reply without `method` is not matched). Those entries are consumed.
    fn take_awaited(&mut self, v: &Value) -> bool {
        let Some(elems) = elements(v).filter(|e| !e.is_empty()) else { return false };
        let Some(keys) = elems
            .iter()
            .map(|e| Some((e.get("id")?.to_string(), method_of(e)?.to_owned())))
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        if !keys.iter().all(|k| self.awaiting.contains(k)) {
            return false;
        }
        for k in &keys {
            if let Some(pos) = self.awaiting.iter().position(|a| a == k) {
                self.awaiting.remove(pos);
            }
        }
        true
    }

    /// One line from the imager. Replies to plaintext requests go back plain. Armed, device-initiated output (no `id`)
    /// whose `method` is allowlisted goes plain and everything else, including replies to sealed requests, is sealed
    /// (R39). Unverified, events go plain, since an admitted connection still receives broadcasts (spec
    /// `events/envelope.md` R13) and output to an unarmed recipient is plaintext (R39); other replies are dropped.
    pub fn from_upstream(&mut self, line: &str) -> Vec<Out> {
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            return vec![];
        }
        let parsed = serde_json::from_str::<Value>(line).ok();
        if parsed.as_ref().is_some_and(|v| self.take_awaited(v)) {
            return vec![Out::ToClient(line.to_owned())];
        }
        let State::Armed(session) = &mut self.state else {
            return if parsed.as_ref().is_some_and(is_broadcast) { vec![Out::ToClient(line.to_owned())] } else { vec![] };
        };
        let allowlisted = parsed.as_ref().and_then(elements).is_some_and(|e| {
            !e.is_empty()
                && e.iter().all(|x| x.get("id").is_none() && method_of(x).is_some_and(|m| PLAINTEXT_METHODS.contains(&m)))
        });
        if allowlisted {
            return vec![Out::ToClient(line.to_owned())];
        }
        match session.seal(line) {
            Ok(record) => vec![Out::ToClient(record)],
            Err(_) => vec![Out::Close("upstream line cannot be sealed")],
        }
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
