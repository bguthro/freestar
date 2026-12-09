// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::mount::{Serial, StreamSerial};
use crate::protocol::Request;
use serde_json::json;
use std::io::Read;
use std::os::unix::net::UnixStream;

/// A mount that records what it is sent and can be told to speak.
fn mount() -> (Arc<Mount>, UnixStream, Arc<Mutex<Vec<u8>>>) {
    let (a, b) = UnixStream::pair().unwrap();
    let got = Arc::new(Mutex::new(Vec::new()));
    let (g, mut r) = (got.clone(), b.try_clone().unwrap());
    std::thread::spawn(move || {
        let mut buf = [0u8; 64];
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                return;
            }
            g.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    (Arc::new(Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_millis(300))), b, got)
}

fn raw(m: Arc<Mount>, adm: Admission) -> (RawRunning, Arc<Bridge>) {
    let br = Bridge::new(m, adm);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    (spawn_raw(l, br.clone(), 4).unwrap(), br)
}

fn wait_for(mut f: impl FnMut() -> bool) -> bool {
    for _ in 0..100 {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn client_bytes_reach_the_line_and_line_bytes_reach_every_client() {
    let (m, mut line, got) = mount();
    let (srv, br) = raw(m, Admission::Open);
    let mut c1 = TcpStream::connect(srv.addr).unwrap();
    let mut c2 = TcpStream::connect(srv.addr).unwrap();
    assert!(wait_for(|| br.client_count() == 2));
    c1.write_all(b":GVT#").unwrap();
    assert!(wait_for(|| got.lock().unwrap().as_slice() == b":GVT#"));
    line.write_all(b"HELLO#").unwrap();
    for c in [&mut c1, &mut c2] {
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buf = [0u8; 6];
        c.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"HELLO#");
    }
}

#[test]
fn the_driver_still_gets_its_replies_while_a_bridge_client_is_connected() {
    let (a, mut b) = UnixStream::pair().unwrap();
    std::thread::spawn(move || {
        let mut buf = [0u8; 32];
        while let Ok(n) = b.read(&mut buf) {
            if n == 0 {
                return;
            }
            if &buf[..n] == b":GU#" {
                std::thread::sleep(Duration::from_millis(80));
                let _ = b.write_all(b"n01#");
            }
        }
    });
    let m = Arc::new(Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_secs(2)));
    let (srv, br) = raw(m.clone(), Admission::Open);
    let _c = TcpStream::connect(srv.addr).unwrap();
    assert!(wait_for(|| br.client_count() == 1));
    for _ in 0..5 {
        assert_eq!(m.status().unwrap(), "n01", "the reader thread must not steal the reply");
    }
}

#[test]
fn signed_admission_fails_closed() {
    let (m, _line, _got) = mount();
    let (srv, br) = raw(m, Admission::Signed);
    let mut c = TcpStream::connect(srv.addr).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut buf = [0u8; 1];
    assert!(matches!(c.read(&mut buf), Ok(0) | Err(_)));
    assert_eq!(br.client_count(), 0);
}

#[test]
fn a_client_over_the_cap_is_refused() {
    let (m, _line, _got) = mount();
    let br = Bridge::new(m, Admission::Open);
    let srv = spawn_raw(TcpListener::bind("127.0.0.1:0").unwrap(), br.clone(), 1).unwrap();
    let _c1 = TcpStream::connect(srv.addr).unwrap();
    assert!(wait_for(|| br.client_count() == 1));
    let mut c2 = TcpStream::connect(srv.addr).unwrap();
    c2.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut buf = [0u8; 1];
    assert!(matches!(c2.read(&mut buf), Ok(0) | Err(_)));
}

fn ctl(c: &Control, method: &str, params: Value) -> Result<Success, Failure> {
    c.call(&Request { method: method.into(), id: json!(1), params }, &Hub::default())
}

#[test]
fn set_settings_checks_the_shape_and_always_answers_zero() {
    let (m, _l, _g) = mount();
    let br = Bridge::new(m, Admission::Open);
    let c = Control(br.clone());
    assert_eq!(ctl(&c, "set_settings", json!({"setting":{"baudrate":9600}})).unwrap().result, "0");
    assert_eq!(br.settings().baudrate, 9600);
    assert_eq!(br.settings().word_size, 8, "an absent member keeps its value");
    assert_eq!(ctl(&c, "set_settings", json!([{"setting":{"parity":"even","stop_bits":-1}}])).unwrap().result, "0");
    assert_eq!(br.settings().parity, 0, "a string parity is ignored");
    assert_eq!(ctl(&c, "set_settings", json!({"setting":5})).unwrap_err().0, 107);
    assert_eq!(ctl(&c, "set_settings", json!(null)).unwrap_err().0, 107);
    assert_eq!(br.unapplied.lock().unwrap().len(), 1, "the one real change was stored but not applied");
}

#[test]
fn disconnect_closes_the_line_and_it_reopens_on_the_next_write() {
    let opened = Arc::new(Mutex::new(Vec::<UnixStream>::new()));
    let o = opened.clone();
    let opener: crate::mount::Opener = Box::new(move || {
        let (a, b) = UnixStream::pair()?;
        o.lock().unwrap().push(b);
        Ok(Box::new(StreamSerial(a)) as Box<dyn Serial>)
    });
    let m = Arc::new(Mount::new(None).with_opener(opener));
    let c = Control(Bridge::new(m.clone(), Admission::Open));
    m.bridge_write(b"x").unwrap();
    assert_eq!(opened.lock().unwrap().len(), 1);
    assert_eq!(ctl(&c, "disconnect", Value::Null).unwrap().result, "0");
    assert_eq!(ctl(&c, "disconnect", Value::Null).unwrap().result, "0", "always 0, even twice");
    m.bridge_write(b"y").unwrap();
    assert_eq!(opened.lock().unwrap().len(), 2);
    assert_eq!(ctl(&c, "nope", Value::Null).unwrap_err().0, 103);
}

#[test]
fn a_client_that_hangs_up_frees_its_slot_even_if_the_mount_never_speaks() {
    // review: slots were only freed when a later broadcast failed, and the mount speaks only when spoken to
    let (m, _line, _got) = mount();
    let br = Bridge::new(m, Admission::Open);
    let srv = spawn_raw(TcpListener::bind("127.0.0.1:0").unwrap(), br.clone(), 2).unwrap();
    for _ in 0..4 {
        let c = TcpStream::connect(srv.addr).unwrap();
        assert!(wait_for(|| br.client_count() == 1));
        drop(c);
        assert!(wait_for(|| br.client_count() == 0), "the slot was not freed");
    }
}

// ---- signed admission -------------------------------------------------------------------------------------------------
// The key pair in src/testdata is a throwaway generated for these tests; it is not ZWO's and opens nothing.

use rsa::pkcs1v15::{Signature, SigningKey};
use rsa::pkcs8::DecodePrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use std::net::IpAddr;

const TEST_PRIVATE: &str = include_str!("testdata/signed-test-key.pem");
const TEST_PUBLIC: &str = include_str!("testdata/signed-test-key.pub.pem");

fn sign(data: &str) -> String {
    use base64::Engine;
    let k = SigningKey::<sha1::Sha1>::new(rsa::RsaPrivateKey::from_pkcs8_pem(TEST_PRIVATE).unwrap());
    let sig: Signature = k.sign(data.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(sig.to_bytes())
}

fn signed_bridge() -> (Arc<Bridge>, Control, UnixStream, Arc<Mutex<Vec<u8>>>) {
    let (m, line, got) = mount();
    let br = Bridge::with_key(m, Admission::Signed, crate::bridge::parse_public_key(TEST_PUBLIC));
    (br.clone(), Control(br), line, got)
}

fn conn(id: u64, ip: &str) -> ConnInfo {
    ConnInfo { id, peer: ip.parse::<IpAddr>().unwrap() }
}

fn call(c: &Control, ci: &ConnInfo, method: &str, params: Value) -> Result<Success, Failure> {
    c.call_conn(&Request { method: method.into(), id: json!(1), params }, &Hub::default(), ci)
}

fn challenge(c: &Control, ci: &ConnInfo) -> String {
    let r = call(c, ci, "get_verify_str", Value::Null).unwrap();
    serde_json::from_str::<Value>(&r.result).unwrap()["str"].as_str().unwrap().to_owned()
}

#[test]
fn get_verify_str_issues_a_fresh_32_character_challenge() {
    let (_br, c, _l, _g) = signed_bridge();
    let ci = conn(1, "10.0.0.5");
    let (a, b) = (challenge(&c, &ci), challenge(&c, &ci));
    assert_eq!((a.len(), b.len()), (32, 32));
    assert_ne!(a, b);
}

#[test]
fn a_correct_signature_verifies_the_client_and_its_address_is_admitted() {
    let (br, c, _l, _g) = signed_bridge();
    let ci = conn(1, "10.0.0.5");
    assert!(!br.admitted("10.0.0.5".parse().unwrap()));
    let data = challenge(&c, &ci);
    let r = call(&c, &ci, "verify_client", json!({"sign": sign(&data), "data": data})).unwrap();
    assert_eq!(r.result, "0");
    assert!(br.admitted("10.0.0.5".parse().unwrap()));
    assert!(!br.admitted("10.0.0.6".parse().unwrap()), "admission is by source address");
}

#[test]
fn a_wrong_signature_a_foreign_challenge_or_no_challenge_is_refused_with_207() {
    let (br, c, _l, _g) = signed_bridge();
    let ci = conn(1, "10.0.0.5");
    let ip: IpAddr = "10.0.0.5".parse().unwrap();
    // no get_verify_str yet
    assert_eq!(call(&c, &ci, "verify_client", json!({"sign": sign("x"), "data": "x"})).unwrap_err().0, 207);
    let data = challenge(&c, &ci);
    // a signature over something else
    assert_eq!(call(&c, &ci, "verify_client", json!({"sign": sign("other"), "data": data})).unwrap_err().0, 207);
    // a valid signature, but over data that is not the challenge this connection was given
    let data = challenge(&c, &ci);
    assert_eq!(call(&c, &ci, "verify_client", json!({"sign": sign("other"), "data": "other"})).unwrap_err().0, 207);
    // not base64, and a truncated signature
    assert_eq!(call(&c, &ci, "verify_client", json!({"sign": "!!!", "data": data})).unwrap_err().0, 207);
    assert_eq!(call(&c, &ci, "verify_client", json!({"sign": "AAAA", "data": data})).unwrap_err().0, 207);
    assert!(!br.admitted(ip));
}

#[test]
fn a_challenge_is_good_for_one_attempt() {
    let (br, c, _l, _g) = signed_bridge();
    let ci = conn(1, "10.0.0.5");
    let data = challenge(&c, &ci);
    let good = json!({"sign": sign(&data), "data": data});
    assert!(call(&c, &ci, "verify_client", good.clone()).is_ok());
    // replaying the same pair on another connection (an eavesdropper) does not verify it
    let other = conn(2, "10.0.0.9");
    assert_eq!(call(&c, &other, "verify_client", good).unwrap_err().0, 207);
    assert!(!br.admitted("10.0.0.9".parse().unwrap()));
}

#[test]
fn wrong_parameter_types_answer_105() {
    let (_br, c, _l, _g) = signed_bridge();
    let ci = conn(1, "10.0.0.5");
    challenge(&c, &ci);
    for p in [Value::Null, json!({"sign": 5, "data": "x"}), json!({"sign": "x"}), json!({"data": "x"}), json!("x")] {
        assert_eq!(call(&c, &ci, "verify_client", p).unwrap_err().0, 105);
    }
}

#[test]
fn a_new_get_verify_str_or_a_failed_attempt_clears_verification() {
    let (br, c, _l, _g) = signed_bridge();
    let ci = conn(1, "10.0.0.5");
    let ip: IpAddr = "10.0.0.5".parse().unwrap();
    let data = challenge(&c, &ci);
    call(&c, &ci, "verify_client", json!({"sign": sign(&data), "data": data})).unwrap();
    assert!(br.admitted(ip));
    challenge(&c, &ci);
    assert!(!br.admitted(ip), "get_verify_str resets the socket");
    let data = challenge(&c, &ci);
    call(&c, &ci, "verify_client", json!({"sign": sign(&data), "data": data})).unwrap();
    assert!(br.admitted(ip));
    let _ = call(&c, &ci, "verify_client", json!({"sign": "AAAA", "data": "x"}));
    assert!(!br.admitted(ip), "a failed attempt leaves the socket unverified");
}

#[test]
fn signed_without_a_usable_key_verifies_nobody() {
    let (m, _l, _g) = mount();
    let br = Bridge::with_key(m, Admission::Signed, None);
    let c = Control(br.clone());
    let ci = conn(1, "10.0.0.5");
    let data = challenge(&c, &ci);
    assert_eq!(call(&c, &ci, "verify_client", json!({"sign": sign(&data), "data": data})).unwrap_err().0, 207);
    assert!(!br.admitted("10.0.0.5".parse().unwrap()));
}

#[test]
fn open_admission_does_not_answer_the_handshake() {
    let (m, _l, _g) = mount();
    let c = Control(Bridge::new(m, Admission::Open));
    assert_eq!(call(&c, &conn(1, "10.0.0.5"), "get_verify_str", Value::Null).unwrap_err().0, 103);
}

#[test]
fn a_4030_client_is_admitted_only_while_its_address_has_a_verified_4040_client() {
    let (br, c, _l, _g) = signed_bridge();
    let srv = spawn_raw(TcpListener::bind("127.0.0.1:0").unwrap(), br.clone(), 4).unwrap();
    let refused = |srv: &RawRunning| {
        let mut s = TcpStream::connect(srv.addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        matches!(s.read(&mut [0u8; 1]), Ok(0) | Err(_))
    };
    assert!(refused(&srv), "before verifying");
    let ci = conn(1, "127.0.0.1");
    let data = challenge(&c, &ci);
    call(&c, &ci, "verify_client", json!({"sign": sign(&data), "data": data})).unwrap();
    let mut s = TcpStream::connect(srv.addr).unwrap();
    assert!(wait_for(|| br.client_count() == 1), "admitted once verified");
    // the verified 4040 client goes away: the 4030 connection is closed with it
    c.closed(&ci);
    s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    assert!(matches!(s.read(&mut [0u8; 1]), Ok(0) | Err(_)));
    assert!(wait_for(|| br.client_count() == 0));
    assert!(refused(&srv), "and a new one is refused again");
}

#[test]
fn a_second_verified_client_at_the_address_keeps_the_bridge_open() {
    let (br, c, _l, _g) = signed_bridge();
    let srv = spawn_raw(TcpListener::bind("127.0.0.1:0").unwrap(), br.clone(), 4).unwrap();
    let (a, b) = (conn(1, "127.0.0.1"), conn(2, "127.0.0.1"));
    for ci in [&a, &b] {
        let data = challenge(&c, ci);
        call(&c, ci, "verify_client", json!({"sign": sign(&data), "data": data})).unwrap();
    }
    let mut s = TcpStream::connect(srv.addr).unwrap();
    assert!(wait_for(|| br.client_count() == 1));
    c.closed(&a);
    s.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    assert!(matches!(s.read(&mut [0u8; 1]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut));
    assert_eq!(br.client_count(), 1);
}

#[test]
fn public_keys_parse_in_both_pem_forms_and_garbage_does_not() {
    assert!(crate::bridge::parse_public_key(TEST_PUBLIC).is_some());
    assert!(crate::bridge::parse_public_key("-----BEGIN PUBLIC KEY-----\nAAAA\n-----END PUBLIC KEY-----\n").is_none());
    assert!(crate::bridge::parse_public_key("").is_none());
}
