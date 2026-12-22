// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use base64::Engine;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use rsa::{Oaep, RsaPrivateKey};
use seestar_crypto::{Role, Session};
use serde_json::{json, Value};

// throwaway test keypair, not ZWO's
const TEST_PRIVATE: &str = include_str!("../../seestar-crypto/src/testdata/signed-test-key.pem");
const TEST_PUBLIC: &str = include_str!("../../seestar-crypto/src/testdata/signed-test-key.pub.pem");
const CHALLENGE: &str = "dGVzdC1jaGFsbGVuZ2UtMDEyMzQ1Njc4";
const SECRET: [u8; 48] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
    33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48,
];

fn key() -> Arc<RsaPublicKey> {
    Arc::new(seestar_crypto::parse_public_key(TEST_PUBLIC).unwrap())
}

fn private() -> RsaPrivateKey {
    RsaPrivateKey::from_pkcs8_pem(TEST_PRIVATE).unwrap()
}

fn sign(data: &str) -> String {
    let sig = SigningKey::<sha1::Sha1>::new(private()).sign(data.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(sig.to_bytes())
}

fn fixed() -> ClientSession {
    ClientSession::with_fixed(key(), CHALLENGE, SECRET)
}

fn verify_line(id: u64, data: &str, sign: &str) -> String {
    json!({"id": id, "method": "verify_client", "params": {"sign": sign, "data": data}}).to_string()
}

/// The one line in `out`, which must be a single `ToClient`.
fn one_to_client(out: Vec<Out>) -> String {
    match out.as_slice() {
        [Out::ToClient(l)] => l.clone(),
        other => panic!("expected one ToClient, got {other:?}"),
    }
}

fn parse(line: &str) -> Value {
    serde_json::from_str(line).unwrap()
}

/// A session that has passed the handshake, and the client's side of its rpc1 session.
fn armed() -> (ClientSession, Session) {
    let mut s = fixed();
    one_to_client(s.from_client(r#"{"id":1,"method":"get_verify_str"}"#));
    let reply = parse(&one_to_client(s.from_client(&verify_line(2, CHALLENGE, &sign(CHALLENGE)))));
    assert_eq!(reply["code"], 0);
    assert!(s.verified());
    (s, Session::new(&SECRET, Role::Client))
}

fn is_close(out: &[Out]) -> bool {
    matches!(out, [Out::Close(_)])
}

#[test]
fn unverified_only_test_connection_is_forwarded() {
    let mut s = fixed();
    let line = r#"{"id":3,"method":"test_connection"}"#;
    assert_eq!(s.from_client(line), vec![Out::ToUpstream(line.into())]);
    assert_eq!(s.from_client(r#"{"id":4,"method":"get_device_state"}"#), vec![]);
    assert!(!s.verified());
}

/// `popen` with params nested `depth` arrays deep.
fn nested_popen(depth: usize) -> String {
    format!(r#"{{"id":1,"method":"popen","params":{}1{}}}"#, "[".repeat(depth), "]".repeat(depth))
}

#[test]
fn unverified_unparsable_request_closes() {
    let deep = nested_popen(129);
    assert!(serde_json::from_str::<Value>(&deep).is_err(), "past serde_json's depth limit");
    for line in ["not json", r#"{"id":1,"method":"popen","params":{"cmd":"id"}"#, deep.as_str()] {
        let mut s = fixed();
        assert_eq!(s.from_client(line), vec![Out::Close("unparsable request")], "{line}");
    }
}

#[test]
fn sealed_unparsable_request_closes_and_is_not_relayed() {
    let deep = nested_popen(129);
    assert!(serde_json::from_str::<Value>(&deep).is_err(), "past serde_json's depth limit");
    for text in [r#"{"id":1,"method":"popen","params":{"cmd":"id"}"#, "not json", deep.as_str()] {
        let (mut s, mut c) = armed();
        assert_eq!(s.from_client(&c.seal(text).unwrap()), vec![Out::Close("unparsable request")], "{text}");
    }
}

#[test]
fn sealed_request_nested_ten_deep_is_forwarded() {
    let (mut s, mut c) = armed();
    let text = format!(r#"{{"id":7,"method":"get_device_state","params":{}1{}}}"#, "[".repeat(10), "]".repeat(10));
    assert_eq!(s.from_client(&c.seal(&text).unwrap()), vec![Out::ToUpstream(text)]);
}

#[test]
fn get_verify_str_is_answered_locally() {
    let mut s = ClientSession::new(key());
    let r = parse(&one_to_client(s.from_client(r#"{"id":5,"method":"get_verify_str"}"#)));
    assert_eq!(r["id"], 5);
    assert_eq!(r["code"], 0);
    assert_eq!(r["method"], "get_verify_str");
    assert_eq!(r["jsonrpc"], "2.0");
    assert!(r["Timestamp"].is_string());
    assert_eq!(r["result"]["str"].as_str().unwrap().len(), 32);
    let names: Vec<&str> = r.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(names, ["jsonrpc", "Timestamp", "method", "result", "code", "id"]);
}

#[test]
fn verify_client_good_signature_returns_envelope() {
    let mut s = fixed();
    let c = parse(&one_to_client(s.from_client(r#"{"id":1,"method":"get_verify_str"}"#)));
    assert_eq!(c["result"]["str"], CHALLENGE);
    let r = parse(&one_to_client(s.from_client(&verify_line(2, CHALLENGE, &sign(CHALLENGE)))));
    assert_eq!(r["code"], 0);
    assert_eq!(r["id"], 2);
    assert_eq!(r["method"], "verify_client");
    let env = r["result"]["key_envelope"].as_object().unwrap();
    let names: Vec<&str> = env.keys().map(|k| k.as_str()).collect();
    assert_eq!(names, ["version", "wrap", "kdf", "cipher", "msg_fmt", "data"]);
    let data = base64::engine::general_purpose::STANDARD.decode(env["data"].as_str().unwrap()).unwrap();
    let label = format!("seestar-rpc-envelope-v1:{CHALLENGE}");
    let secret = private().decrypt(Oaep::new_with_label::<sha2::Sha256, _>(label), &data).unwrap();
    assert_eq!(secret, SECRET);
    assert!(s.verified());
}

#[test]
fn verify_client_with_a_real_random_challenge() {
    let mut s = ClientSession::new(key());
    let c = parse(&one_to_client(s.from_client(r#"{"id":1,"method":"get_verify_str"}"#)));
    let ch = c["result"]["str"].as_str().unwrap().to_owned();
    let r = parse(&one_to_client(s.from_client(&verify_line(2, &ch, &sign(&ch)))));
    assert_eq!(r["code"], 0);
    assert!(s.verified());
}

#[test]
fn verify_client_bad_signature_is_207() {
    let mut s = fixed();
    s.from_client(r#"{"id":1,"method":"get_verify_str"}"#);
    let r = parse(&one_to_client(s.from_client(&verify_line(2, CHALLENGE, &sign("something else")))));
    assert_eq!(r["code"], 207);
    assert_eq!(r["id"], 2);
    assert!(r["error"].is_string());
    assert!(!s.verified());
    // the challenge was consumed: the right signature no longer works
    let r = parse(&one_to_client(s.from_client(&verify_line(3, CHALLENGE, &sign(CHALLENGE)))));
    assert_eq!(r["code"], 207);
}

#[test]
fn verify_client_mismatching_data_is_207() {
    let mut s = fixed();
    s.from_client(r#"{"id":1,"method":"get_verify_str"}"#);
    let other = "b3RoZXItY2hhbGxlbmdlLTAxMjM0NTY3";
    let r = parse(&one_to_client(s.from_client(&verify_line(2, other, &sign(other)))));
    assert_eq!(r["code"], 207);
    assert!(!s.verified());
}

#[test]
fn verify_client_without_challenge_is_207() {
    let mut s = fixed();
    let r = parse(&one_to_client(s.from_client(&verify_line(2, CHALLENGE, &sign(CHALLENGE)))));
    assert_eq!(r["code"], 207);
    assert!(!s.verified());
}

#[test]
fn a_good_verify_consumes_the_challenge() {
    let (mut s, _c) = armed();
    let r = parse(&one_to_client(s.from_client(&verify_line(3, CHALLENGE, &sign(CHALLENGE)))));
    assert_eq!(r["code"], 207);
    assert!(!s.verified(), "a well-typed verify_client resets the session before it checks");
}

#[test]
fn verify_client_bad_params_is_105() {
    for params in [json!(null), json!("x"), json!([{"sign": "a", "data": "b"}]), json!({"sign": 1, "data": "b"}), json!({"data": "b"})] {
        let mut s = fixed();
        s.from_client(r#"{"id":1,"method":"get_verify_str"}"#);
        let line = json!({"id": 2, "method": "verify_client", "params": params}).to_string();
        let r = parse(&one_to_client(s.from_client(&line)));
        assert_eq!(r["code"], 105, "{params}");
        // a type rejection happens before the reset: the challenge is still good
        let r = parse(&one_to_client(s.from_client(&verify_line(3, CHALLENGE, &sign(CHALLENGE)))));
        assert_eq!(r["code"], 0);
    }
    let mut s = fixed();
    let r = parse(&one_to_client(s.from_client(r#"{"id":2,"method":"verify_client"}"#)));
    assert_eq!(r["code"], 105);
}

#[test]
fn armed_record_is_decrypted_and_forwarded() {
    let (mut s, mut c) = armed();
    let text = r#"{"id":7,"method":"get_device_state"}"#;
    assert_eq!(s.from_client(&c.seal(text).unwrap()), vec![Out::ToUpstream(text.into())]);
}

#[test]
fn armed_plain_allowlisted_is_forwarded_and_its_reply_goes_back_plain() {
    let (mut s, _c) = armed();
    let line = r#"{"id":9,"method":"test_connection"}"#;
    assert_eq!(s.from_client(line), vec![Out::ToUpstream(line.into())]);
    let reply = r#"{"jsonrpc":"2.0","method":"test_connection","result":"server connected!","code":0,"id":9}"#;
    assert_eq!(s.from_upstream(reply), vec![Out::ToClient(reply.into())]);
}

#[test]
fn unverified_test_connection_reply_goes_back_and_other_replies_are_dropped() {
    let mut s = fixed();
    s.from_client(r#"{"id":"t","method":"test_connection"}"#);
    assert_eq!(s.from_upstream(r#"{"id":8,"code":0}"#), vec![]);
    assert_eq!(s.from_upstream(r#"{"Event":"PiStatus","id":8}"#), vec![], "a line with an id is a reply, not an event");
    let reply = r#"{"method":"test_connection","result":"server connected!","code":0,"id":"t"}"#;
    assert_eq!(s.from_upstream(reply), vec![Out::ToClient(reply.into())]);
    // answered once only
    assert_eq!(s.from_upstream(reply), vec![]);
}

#[test]
fn armed_plain_other_closes() {
    let (mut s, _c) = armed();
    assert!(is_close(&s.from_client(r#"{"id":10,"method":"pi_get_time"}"#)));
}

#[test]
fn armed_plain_malformed_closes() {
    for line in ["not json", "[]", r#"[{"id":1}]"#, r#"{"id":1,"method":5}"#, r#"[{"id":1,"method":"test_connection"},{"id":2,"method":"pi_get_time"}]"#] {
        let (mut s, _c) = armed();
        assert!(is_close(&s.from_client(line)), "{line}");
    }
}

#[test]
fn armed_bad_record_closes() {
    let (mut s, mut c) = armed();
    let mut rec = c.seal(r#"{"id":7,"method":"get_device_state"}"#).unwrap();
    let last = rec.pop().unwrap();
    rec.push(if last == 'A' { 'B' } else { 'A' });
    assert!(is_close(&s.from_client(&rec)));
    let (mut s, _c) = armed();
    assert!(is_close(&s.from_client("rpc1:!!!")));
}

#[test]
fn armed_replay_closes() {
    let (mut s, mut c) = armed();
    let rec = c.seal(r#"{"id":7,"method":"get_device_state"}"#).unwrap();
    assert_eq!(s.from_client(&rec).len(), 1);
    assert_eq!(s.from_client(&rec), vec![Out::Close("bad record: Replay")]);
}

#[test]
fn upstream_reply_and_events_are_sealed() {
    let (mut s, mut c) = armed();
    for line in [r#"{"jsonrpc":"2.0","method":"get_device_state","result":{},"code":0,"id":7}"#, r#"{"Event":"PiStatus","temp":30.5}"#, "not json"] {
        let out = one_to_client(s.from_upstream(line));
        assert!(out.starts_with("rpc1:"), "{line}");
        assert_eq!(c.open(&out).unwrap(), line);
    }
}

#[test]
fn upstream_empty_line_is_skipped() {
    let (mut s, _c) = armed();
    assert_eq!(s.from_upstream(""), vec![]);
}

#[test]
fn upstream_line_with_allowlisted_method_goes_plain() {
    let (mut s, _c) = armed();
    let line = r#"{"Event":"Something","method":"pi_get_ap","x":1}"#;
    assert_eq!(s.from_upstream(line), vec![Out::ToClient(line.into())]);
    let not = r#"{"Event":"Something","method":"pi_get_time"}"#;
    assert!(one_to_client(s.from_upstream(not)).starts_with("rpc1:"));
}

#[test]
fn new_get_verify_str_drops_the_session() {
    let (mut s, mut c) = armed();
    let r = parse(&one_to_client(s.from_client(r#"{"id":11,"method":"get_verify_str"}"#)));
    assert_eq!(r["code"], 0);
    assert!(!s.verified());
    let rec = c.seal(r#"{"id":12,"method":"get_device_state"}"#).unwrap();
    assert!(is_close(&s.from_client(&rec)));
}

#[test]
fn sealed_get_verify_str_is_answered_locally_in_plain() {
    let (mut s, mut c) = armed();
    let rec = c.seal(r#"{"id":11,"method":"get_verify_str"}"#).unwrap();
    let r = parse(&one_to_client(s.from_client(&rec)));
    assert_eq!(r["result"]["str"], CHALLENGE);
    assert!(!s.verified());
}

#[test]
fn batch_record_is_forwarded_as_one_line() {
    let (mut s, mut c) = armed();
    let text = r#"[{"id":1,"method":"get_device_state"},{"id":2,"method":"pi_get_time"}]"#;
    assert_eq!(s.from_client(&c.seal(text).unwrap()), vec![Out::ToUpstream(text.into())]);
}

#[test]
fn record_with_line_breaks_is_forwarded_as_one_line() {
    let (mut s, mut c) = armed();
    let out = s.from_client(&c.seal("{\"id\":1,\r\n\"method\":\"get_device_state\"}\r\n").unwrap());
    assert_eq!(out, vec![Out::ToUpstream(r#"{"id":1,"method":"get_device_state"}"#.into())]);
    // a hidden second request is not smuggled through as its own line
    let out = s.from_client(&c.seal("{\"id\":2,\"method\":\"pi_get_time\"}\n{\"id\":3,\"method\":\"verify_client\"}").unwrap());
    assert!(is_close(&out), "{out:?}");
}

#[test]
fn verify_methods_are_never_forwarded() {
    let mut s = fixed();
    for line in [
        r#"{"id":1,"method":"get_verify_str"}"#.to_owned(),
        verify_line(2, CHALLENGE, "x"),
        r#"[{"id":3,"method":"test_connection"},{"id":4,"method":"get_verify_str"}]"#.to_owned(),
    ] {
        assert!(!s.from_client(&line).iter().any(|o| matches!(o, Out::ToUpstream(_))), "{line}");
    }
    let (mut s, mut c) = armed();
    let batch = r#"[{"id":3,"method":"get_device_state"},{"id":4,"method":"verify_client","params":{}}]"#;
    let out = s.from_client(&c.seal(batch).unwrap());
    assert!(!out.iter().any(|o| matches!(o, Out::ToUpstream(_))), "{out:?}");
    let (mut s, _c) = armed();
    let out = s.from_client(r#"[{"id":3,"method":"test_connection"},{"id":4,"method":"get_verify_str"}]"#);
    assert!(!out.iter().any(|o| matches!(o, Out::ToUpstream(_))), "{out:?}");
}

#[test]
fn plain_batch_of_allowlisted_methods_is_forwarded_and_its_reply_goes_plain() {
    let (mut s, _c) = armed();
    let line = r#"[{"id":21,"method":"test_connection"},{"id":22,"method":"pi_get_ap"}]"#;
    assert_eq!(s.from_client(line), vec![Out::ToUpstream(line.into())]);
    let reply = r#"[{"method":"test_connection","code":0,"id":21},{"method":"pi_get_ap","code":0,"id":22}]"#;
    assert_eq!(s.from_upstream(reply), vec![Out::ToClient(reply.into())]);
}

#[test]
fn awaiting_plain_ids_are_bounded() {
    let (mut s, mut c) = armed();
    for i in 0..65 {
        s.from_client(&format!(r#"{{"id":{i},"method":"test_connection"}}"#));
    }
    // id 0 was the oldest and fell out: its reply is sealed
    // (the reply carries no allowlisted method of its own: id 0 has no id-less event path either)
    let r0 = r#"{"method":"test_connection","code":0,"id":0}"#;
    let out = one_to_client(s.from_upstream(r0));
    assert_eq!(c.open(&out).unwrap(), r0);
    let r64 = r#"{"method":"test_connection","code":0,"id":64}"#;
    assert_eq!(s.from_upstream(r64), vec![Out::ToClient(r64.into())]);
}

#[test]
fn unverified_record_closes() {
    let mut s = fixed();
    let mut c = Session::new(&SECRET, Role::Client);
    assert!(is_close(&s.from_client(&c.seal(r#"{"id":1,"method":"get_device_state"}"#).unwrap())));
}

#[test]
fn replies_to_sealed_allowlisted_requests_stay_sealed() {
    let (mut s, mut c) = armed();
    for (id, method) in [(30, "test_connection"), (31, "pi_get_ap")] {
        let req = format!(r#"{{"id":{id},"method":"{method}"}}"#);
        assert_eq!(s.from_client(&c.seal(&req).unwrap()), vec![Out::ToUpstream(req)]);
        let reply = format!(r#"{{"jsonrpc":"2.0","method":"{method}","result":{{}},"code":0,"id":{id}}}"#);
        let out = one_to_client(s.from_upstream(&reply));
        assert!(out.starts_with("rpc1:"), "{reply}");
        assert_eq!(c.open(&out).unwrap(), reply);
    }
}

#[test]
fn a_sealed_request_reusing_an_awaited_id_gets_a_sealed_reply() {
    let (mut s, mut c) = armed();
    s.from_client(r#"{"id":40,"method":"test_connection"}"#);
    s.from_client(&c.seal(r#"{"id":40,"method":"get_device_state"}"#).unwrap());
    let reply = r#"{"code":0,"id":40}"#;
    assert_eq!(c.open(&one_to_client(s.from_upstream(reply))).unwrap(), reply);
}

#[test]
fn duplicate_method_or_id_is_dropped_when_unverified() {
    let mut s = fixed();
    for line in [
        r#"{"id":1,"method":"get_device_state","method":"test_connection"}"#,
        r#"{"id":1,"id":2,"method":"test_connection"}"#,
        r#"[{"id":1,"method":"test_connection"},{"id":2,"method":"pi_get_time","method":"test_connection"}]"#,
        r#"{"id":1,"method":"get_device_state","meth\u006fd":"test_connection"}"#,
    ] {
        assert_eq!(s.from_client(line), vec![], "{line}");
    }
}

#[test]
fn duplicate_method_or_id_closes_when_armed() {
    for line in [
        r#"{"id":1,"method":"get_device_state","method":"test_connection"}"#,
        r#"{"id":1,"id":2,"method":"test_connection"}"#,
        r#"[{"id":1,"method":"pi_get_ap"},{"id":2,"method":"pi_get_time","method":"pi_get_ap"}]"#,
    ] {
        let (mut s, mut c) = armed();
        assert!(is_close(&s.from_client(line)), "{line}");
        let (mut s, _c2) = armed();
        assert!(is_close(&s.from_client(&c.seal(line).unwrap())), "sealed {line}");
    }
}

#[test]
fn plain_requests_are_forwarded_as_checked() {
    let mut s = fixed();
    let out = s.from_client(r#"{ "id" : 1 , "method" : "test_connection" }"#);
    assert_eq!(out, vec![Out::ToUpstream(r#"{"id":1,"method":"test_connection"}"#.into())]);
}

#[test]
fn sealed_reply_stays_sealed_when_a_plain_request_reuses_its_id() {
    let (mut s, mut c) = armed();
    s.from_client(&c.seal(r#"{"id":7,"method":"get_device_state"}"#).unwrap());
    s.from_client(r#"{"id":7,"method":"test_connection"}"#);
    let reply = r#"{"jsonrpc":"2.0","method":"get_device_state","result":{},"code":0,"id":7}"#;
    assert_eq!(c.open(&one_to_client(s.from_upstream(reply))).unwrap(), reply);
    let plain = r#"{"jsonrpc":"2.0","method":"test_connection","result":"server connected!","code":0,"id":7}"#;
    assert_eq!(s.from_upstream(plain), vec![Out::ToClient(plain.into())]);
}

#[test]
fn reply_without_method_to_an_awaited_id_stays_sealed() {
    let (mut s, mut c) = armed();
    s.from_client(r#"{"id":8,"method":"test_connection"}"#);
    let reply = r#"{"code":0,"id":8}"#;
    assert_eq!(c.open(&one_to_client(s.from_upstream(reply))).unwrap(), reply);
}

#[test]
fn sealed_reply_is_not_sent_plain_after_a_re_handshake() {
    let (mut s, mut c) = armed();
    s.from_client(&c.seal(r#"{"id":7,"method":"get_device_state"}"#).unwrap());
    s.from_client(r#"{"id":1,"method":"get_verify_str"}"#);
    s.from_client(r#"{"id":7,"method":"test_connection"}"#);
    let reply = r#"{"jsonrpc":"2.0","method":"get_device_state","result":{},"code":0,"id":7}"#;
    assert_eq!(s.from_upstream(reply), vec![]);
}

#[test]
fn unverified_client_gets_broadcast_events_plain() {
    // spec events/envelope.md R13: an admitted, unverified connection still receives broadcasts; plaintext (R39)
    let mut s = fixed();
    for line in [r#"{"Event":"PiStatus","Timestamp":"1.0","temp":30}"#, r#"{"Event":"Alert","code":1}"#] {
        assert_eq!(s.from_upstream(line), vec![Out::ToClient(line.into())], "{line}");
    }
}

#[test]
fn unverified_client_does_not_get_the_version_greeting_or_non_events() {
    // the greeting describes the imager's loopback view (is_verified true), not the outside client's
    let mut s = fixed();
    for line in [r#"{"Event":"Version","Timestamp":"1.0","is_verified":true}"#, r#"[{"Event":"PiStatus"}]"#, "not json"] {
        assert_eq!(s.from_upstream(line), vec![], "{line}");
    }
}

#[test]
fn nothing_the_imager_sends_is_sent_back_to_it() {
    let lines = [r#"{"id":7,"code":0}"#, r#"{"Event":"PiStatus"}"#, r#"{"Event":"S","method":"pi_get_ap"}"#, "not json", ""];
    let (mut armed, _c) = armed();
    let mut plain = fixed();
    for line in lines {
        for s in [&mut armed, &mut plain] {
            assert!(s.from_upstream(line).iter().all(|o| !matches!(o, Out::ToUpstream(_))), "{line}");
        }
    }
}

#[test]
fn a_blank_line_is_ignored_before_and_after_verification_as_stock_ignores_it() {
    // stock, read on loopback 4700 on 2026-12-21: a blank line gets no reply and the connection stays
    let mut plain = fixed();
    for line in ["", "\r\n", "   ", " \t "] {
        assert_eq!(plain.from_client(line), vec![], "{line:?}");
    }
    let (mut s, _c) = armed();
    assert_eq!(s.from_client(""), vec![]);
    assert!(is_close(&plain.from_client("not json")), "a line that is not JSON still closes");
}

