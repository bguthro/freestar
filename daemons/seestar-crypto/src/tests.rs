// SPDX-License-Identifier: GPL-3.0-or-later
// The key pair in src/testdata is a throwaway generated for these tests; it is not ZWO's and opens nothing.
use super::*;
use base64::Engine;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use rsa::{Oaep, RsaPrivateKey};

const TEST_PRIVATE: &str = include_str!("testdata/signed-test-key.pem");
const TEST_PUBLIC: &str = include_str!("testdata/signed-test-key.pub.pem");

// A test secret only (bytes 0..47).
const SECRET: [u8; 48] = {
    let mut s = [0u8; 48];
    let mut i = 0;
    while i < 48 {
        s[i] = i as u8;
        i += 1;
    }
    s
};
const MSG: &str = r#"{"id":1,"method":"get_device_state"}"#;
const REPLY: &str = r#"{"id":1,"result":0}"#;
// Known answers from tools/research/rpc1_vectors.py (seestar_alp's rpc_crypto.py, secret = bytes 0..47):
// V1, V2 = client encrypt(MSG) at counters 1 and 2; V3 = device-to-client encrypt(REPLY) at counter 1.
const V1: &str = "rpc1:AAECAwQFBgcICQoLDA0ODwAAAAAAAAABYIarFgAAAAAAAAABz1PpLr97KVUDYJBUHi8gCsZJBJBx54rt4jQw3uVyBXXAz5JJFM48zHiucrIDub4i44d5GQ==";
const V2: &str = "rpc1:AAECAwQFBgcICQoLDA0ODwAAAAAAAAACYIarFgAAAAAAAAACJzdDPH7a1w/+6EO6hPCtk5kdj5gLuejJbGWAD1+tbjW377V6aAZxxhaQV4VVkIF+SflUCA==";
const V3: &str = "rpc1:AAECAwQFBgcICQoLDA0ODwAAAAAAAAAB/LZHuAAAAAAAAAABSZXfBQ1I0MkVjomsBJhsQ4Px25r0eMqhKsE2MqGSlrBSJF0=";

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

/// Decode a record, let `f` change the raw bytes, re-encode it canonically.
fn mutate(line: &str, f: impl FnOnce(&mut Vec<u8>)) -> String {
    let mut raw = b64().decode(&line[5..]).unwrap();
    f(&mut raw);
    format!("rpc1:{}", b64().encode(raw))
}

#[test]
fn client_seal_matches_reference_vector() {
    let mut s = Session::new(&SECRET, Role::Client);
    assert_eq!(s.seal(MSG).unwrap(), V1);
    assert_eq!(s.seal(MSG).unwrap(), V2);
}

#[test]
fn device_opens_reference_vector() {
    let mut s = Session::new(&SECRET, Role::Device);
    assert_eq!(s.open(V1).unwrap(), MSG);
    assert_eq!(s.open(V2).unwrap(), MSG);
}

#[test]
fn device_seal_matches_reference_vector() {
    let mut s = Session::new(&SECRET, Role::Device);
    assert_eq!(s.seal(REPLY).unwrap(), V3);
    // and a client opens it
    assert_eq!(Session::new(&SECRET, Role::Client).open(V3).unwrap(), REPLY);
}

#[test]
fn replay_is_rejected() {
    let mut s = Session::new(&SECRET, Role::Device);
    assert_eq!(s.open(V1).unwrap(), MSG);
    assert_eq!(s.open(V1), Err(RecordError::Replay));

    let mut s = Session::new(&SECRET, Role::Device);
    assert_eq!(s.open(V2).unwrap(), MSG);
    assert_eq!(s.open(V1), Err(RecordError::Replay));
}

#[test]
fn rejected_record_does_not_advance_the_counter() {
    let mut s = Session::new(&SECRET, Role::Device);
    let forged = mutate(V2, |r| r[40] ^= 1);
    assert_eq!(s.open(&forged), Err(RecordError::Tag));
    assert_eq!(s.open(V1).unwrap(), MSG);
}

#[test]
fn tamper_is_rejected() {
    let dev = || Session::new(&SECRET, Role::Device);
    assert_eq!(dev().open(&mutate(V1, |r| r[40] ^= 1)), Err(RecordError::Tag));
    assert_eq!(dev().open(&mutate(V1, |r| r[0] ^= 1)), Err(RecordError::WrongSession));
    assert_eq!(dev().open(&mutate(V1, |r| r[24] ^= 1)), Err(RecordError::BadNonce));
    // nonce counter part not matching the header counter
    assert_eq!(dev().open(&mutate(V1, |r| r[35] ^= 1)), Err(RecordError::BadNonce));
    // a device opening its own direction's record: wrong keys, so the nonce prefix does not match
    assert_eq!(dev().open(V3), Err(RecordError::BadNonce));
    assert_eq!(dev().open(&V1[1..]), Err(RecordError::NotRecord));
    assert_eq!(dev().open(MSG), Err(RecordError::NotRecord));
    // non-canonical base64: missing padding, nonzero trailing bits, embedded whitespace, a trailing CR
    let body = &V1[5..];
    assert_eq!(dev().open(&format!("rpc1:{}", body.trim_end_matches('='))), Err(RecordError::BadBase64));
    assert_eq!(dev().open("rpc1:AB=="), Err(RecordError::BadBase64));
    assert_eq!(dev().open(&format!("rpc1:{} ", body)), Err(RecordError::BadBase64));
    assert_eq!(dev().open(&format!("{V1}\r")), Err(RecordError::BadBase64));
    assert_eq!(dev().open("rpc1:!!!!"), Err(RecordError::BadBase64));
    assert_eq!(dev().open(&format!("rpc1:{}", b64().encode([0u8; 51]))), Err(RecordError::Size));
    assert_eq!(dev().open(&mutate(V1, |r| r.truncate(51))), Err(RecordError::Size));
    assert_eq!(dev().open(&format!("rpc1:{}", b64().encode(vec![0u8; 2_097_205]))), Err(RecordError::Size));
    // counter 0 (with a matching nonce) is never accepted
    assert_eq!(dev().open(&mutate(V1, |r| (r[23], r[35]) = (0, 0))), Err(RecordError::Replay));
    // an exhausted send counter refuses to seal rather than wrap and reuse a nonce
    let mut spent = Session::new(&SECRET, Role::Client);
    spent.send_counter = u64::MAX;
    assert_eq!(spent.seal("x"), Err(RecordError::Size));

    let nul = Session::new(&SECRET, Role::Client).seal("a\0b").unwrap();
    assert_eq!(dev().open(&nul), Err(RecordError::Nul));
    let bad_utf8 = {
        // seal raw bytes that are not UTF-8 through the internal helper
        let mut c = Session::new(&SECRET, Role::Client);
        c.seal_bytes(&[0xff, 0xfe]).unwrap()
    };
    assert_eq!(dev().open(&bad_utf8), Err(RecordError::Utf8));
}

#[test]
fn seal_enforces_plaintext_size() {
    let mut c = Session::new(&SECRET, Role::Client);
    assert_eq!(c.seal(""), Err(RecordError::Size));
    let max = "x".repeat(MAX_PLAINTEXT);
    let line = c.seal(&max).unwrap();
    assert_eq!(Session::new(&SECRET, Role::Device).open(&line).unwrap().len(), MAX_PLAINTEXT);
    assert_eq!(c.seal(&format!("{max}x")), Err(RecordError::Size));
    // a well-formed 52-byte record carrying an empty plaintext is refused too, and does not advance the counter
    let empty = Session::new(&SECRET, Role::Client).seal_bytes(&[]).unwrap();
    let mut d = Session::new(&SECRET, Role::Device);
    assert_eq!(d.open(&empty), Err(RecordError::Size));
    assert_eq!(d.open(V1).unwrap(), MSG);
}

#[test]
fn envelope_round_trips_with_label() {
    const CH: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYX";
    let public = parse_public_key(TEST_PUBLIC).unwrap();
    let private = RsaPrivateKey::from_pkcs8_pem(TEST_PRIVATE).unwrap();
    let env = wrap_envelope_with(&public, CH, SECRET).unwrap();
    assert_eq!(env.secret, SECRET);

    let o = env.json.as_object().unwrap();
    assert_eq!(o.keys().collect::<Vec<_>>(), ["version", "wrap", "kdf", "cipher", "msg_fmt", "data"]);
    assert_eq!(o["version"], serde_json::json!(1));
    assert_eq!(o["wrap"], "RSA-OAEP-SHA256");
    assert_eq!(o["kdf"], "HKDF-SHA256");
    assert_eq!(o["cipher"], "AES-128-GCM");
    assert_eq!(o["msg_fmt"], "rpc1");
    let data = b64().decode(o["data"].as_str().unwrap()).unwrap();

    let label = format!("seestar-rpc-envelope-v1:{CH}");
    let opened = private.decrypt(Oaep::new_with_label::<sha2::Sha256, _>(label), &data).unwrap();
    assert_eq!(opened, SECRET);
    for wrong in ["seestar-rpc-envelope-v1:", "seestar-rpc-envelope-v1:AAAA", "", CH] {
        assert!(private.decrypt(Oaep::new_with_label::<sha2::Sha256, _>(wrong), &data).is_err(), "{wrong}");
    }
    assert!(private.decrypt(Oaep::new::<sha2::Sha256>(), &data).is_err());

    // the random form makes a fresh secret each time
    let a = wrap_envelope(&public, CH).unwrap();
    let b = wrap_envelope(&public, CH).unwrap();
    assert_ne!(a.secret, b.secret);
    let data = b64().decode(a.json["data"].as_str().unwrap()).unwrap();
    let label = format!("seestar-rpc-envelope-v1:{CH}");
    assert_eq!(private.decrypt(Oaep::new_with_label::<sha2::Sha256, _>(label), &data).unwrap(), a.secret);
}

#[test]
fn signature_check() {
    let public = parse_public_key(TEST_PUBLIC).unwrap();
    let signer = SigningKey::<sha1::Sha1>::new(RsaPrivateKey::from_pkcs8_pem(TEST_PRIVATE).unwrap());
    let ch = new_challenge().unwrap();
    let sign = b64().encode(signer.sign(ch.as_bytes()).to_bytes());
    assert!(signature_ok(&public, &ch, &sign));
    assert!(signature_ok(&public, &ch, &format!(" {sign}\n")), "surrounding whitespace is trimmed, as in the guider");
    assert!(!signature_ok(&public, &new_challenge().unwrap(), &sign));
    assert!(!signature_ok(&public, &ch, "not base64!"));
    assert!(!signature_ok(&public, &ch, &b64().encode(b"short")));
}

#[test]
fn parse_public_key_accepts_spki_and_pkcs1() {
    use rsa::pkcs1::EncodeRsaPublicKey;
    let spki = parse_public_key(TEST_PUBLIC).unwrap();
    let pkcs1 = spki.to_pkcs1_pem(rsa::pkcs8::LineEnding::LF).unwrap();
    assert_eq!(parse_public_key(&pkcs1).unwrap(), spki);
    assert!(parse_public_key("garbage").is_none());
    assert!(parse_public_key(TEST_PRIVATE).is_none());
}

#[test]
fn challenge_is_32_chars_of_base64() {
    let a = new_challenge().unwrap();
    assert_eq!(a.len(), 32);
    assert_eq!(b64().decode(&a).unwrap().len(), 24);
    assert_ne!(a, new_challenge().unwrap());
}

#[test]
fn plaintext_methods_are_spec_r34() {
    assert_eq!(
        PLAINTEXT_METHODS,
        ["get_verify_str", "verify_client", "pi_set_ap", "pi_get_ap", "pi_station_set", "test_connection"]
    );
}
