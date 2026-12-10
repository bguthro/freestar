// SPDX-License-Identifier: GPL-3.0-or-later
//! Seestar wire crypto, shared by the 4700 front and the guider bridge: the signed handshake (challenge and SHA1withRSA
//! check), the RSA-OAEP key envelope, the HKDF key schedule and the `rpc1:` AES-128-GCM record layer.
//! Wire rules: seestar-spec `spec/control/secure-communication.md` R9 to R16 and R29 to R41.
//!
//! All randomness comes from the OS (`OsRng`, getrandom). Nothing here logs; callers must never log a secret, a key or a
//! record body.
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes128Gcm, Nonce};
use base64::Engine;
use hkdf::Hkdf;
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::pkcs8::DecodePublicKey;
use rsa::rand_core::{OsRng, RngCore};
use rsa::signature::Verifier;
use rsa::{Oaep, RsaPublicKey};
use sha2::Sha256;

#[cfg(test)]
mod tests;

/// Methods that stay plaintext on an armed connection (spec R34).
pub const PLAINTEXT_METHODS: [&str; 6] =
    ["get_verify_str", "verify_client", "pi_set_ap", "pi_get_ap", "pi_station_set", "test_connection"];

/// Largest plaintext one record carries.
pub const MAX_PLAINTEXT: usize = 2_097_152;

const PREFIX: &str = "rpc1:";
const ENVELOPE_LABEL: &str = "seestar-rpc-envelope-v1:";
const SECRET_LEN: usize = 48;
const HEADER_LEN: usize = 36; // session id (16) + counter (8) + nonce (12)
const TAG_LEN: usize = 16;
const MIN_RECORD: usize = HEADER_LEN + TAG_LEN; // 52: a 0-byte plaintext, which open still refuses after the tag check
const MAX_RECORD: usize = HEADER_LEN + MAX_PLAINTEXT + TAG_LEN; // 2,097,204
const AAD_NAMESPACE: &[u8] = b"seestar-field-v1";
// namespace "json" with empty method and field names, each length-prefixed
const AAD_CONTEXT: &[u8] = b"\x00\x04json\x00\x00\x00\x00\x00\x00";
const C2S: (&[u8], u8) = (b"seestar-rpc-v1/json/c2s", 0x00);
const S2C: (&[u8], u8) = (b"seestar-rpc-v1/json/s2c", 0x01);

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

fn random<const N: usize>() -> Option<[u8; N]> {
    let mut b = [0u8; N];
    OsRng.try_fill_bytes(&mut b).ok()?;
    Some(b)
}

// ---------------------------------------------------------------------------------------------------------------------
// Signed handshake

/// A public key from PEM text: `BEGIN PUBLIC KEY` (SPKI) or `BEGIN RSA PUBLIC KEY` (PKCS#1). None for anything else.
pub fn parse_public_key(pem: &str) -> Option<RsaPublicKey> {
    RsaPublicKey::from_public_key_pem(pem).or_else(|_| RsaPublicKey::from_pkcs1_pem(pem)).ok()
}

/// 24 random bytes as base64: 32 characters, like firmware 9.75's challenge. None if the OS has no randomness.
pub fn new_challenge() -> Option<String> {
    Some(b64().encode(random::<24>()?))
}

/// True if `sign_b64` (base64, surrounding whitespace ignored) is a SHA1withRSA PKCS#1 v1.5 signature by `key` over the
/// bytes of `data`.
pub fn signature_ok(key: &RsaPublicKey, data: &str, sign_b64: &str) -> bool {
    let Ok(raw) = b64().decode(sign_b64.trim()) else { return false };
    let Ok(sig) = Signature::try_from(raw.as_slice()) else { return false };
    VerifyingKey::<sha1::Sha1>::new(key.clone()).verify(data.as_bytes(), &sig).is_ok()
}

// ---------------------------------------------------------------------------------------------------------------------
// Key envelope

/// A session secret and the `key_envelope` object that carries it to the client.
pub struct Envelope {
    pub secret: [u8; 48],
    pub json: serde_json::Value,
}

/// Wrap a fresh random 48-byte secret to `key`, bound to `challenge`. None if the OS has no randomness or the wrap fails.
pub fn wrap_envelope(key: &RsaPublicKey, challenge: &str) -> Option<Envelope> {
    wrap_envelope_with(key, challenge, random::<SECRET_LEN>()?)
}

/// Wrap the given secret: RSA-OAEP (SHA-256, MGF1 SHA-256), label `seestar-rpc-envelope-v1:` + challenge.
pub fn wrap_envelope_with(key: &RsaPublicKey, challenge: &str, secret: [u8; 48]) -> Option<Envelope> {
    let label = format!("{ENVELOPE_LABEL}{challenge}");
    let data = key.encrypt(&mut OsRng, Oaep::new_with_label::<Sha256, _>(label), &secret).ok()?;
    let json = serde_json::json!({
        "version": 1,
        "wrap": "RSA-OAEP-SHA256",
        "kdf": "HKDF-SHA256",
        "cipher": "AES-128-GCM",
        "msg_fmt": "rpc1",
        "data": b64().encode(data),
    });
    Some(Envelope { secret, json })
}

// ---------------------------------------------------------------------------------------------------------------------
// rpc1 records

/// Which end of the connection a `Session` is. `Device` seals device-to-client records and opens client-to-device ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    Device,
    Client,
}

/// Why a record was refused.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RecordError {
    /// The line does not start with `rpc1:`.
    NotRecord,
    /// Not canonical standard base64.
    BadBase64,
    /// Decoded record, or plaintext to seal, out of range (or the send counter is exhausted).
    Size,
    /// The session id is not this session's.
    WrongSession,
    /// The nonce is not this direction's prefix followed by the record's counter.
    BadNonce,
    /// The counter is not greater than the last accepted one.
    Replay,
    /// Authentication failed.
    Tag,
    /// The plaintext holds a NUL.
    Nul,
    /// The plaintext is not UTF-8.
    Utf8,
}

struct Direction {
    cipher: Aes128Gcm,
    prefix: [u8; 4],
    aad_byte: u8,
}

impl Direction {
    fn derive(secret: &[u8; 48], (info, aad_byte): (&[u8], u8)) -> Direction {
        let mut okm = [0u8; 20];
        Hkdf::<Sha256>::new(Some(&secret[..16]), &secret[16..])
            .expand(info, &mut okm)
            .expect("20 bytes is a valid HKDF-SHA256 length");
        let cipher = Aes128Gcm::new_from_slice(&okm[..16]).expect("16-byte key");
        let mut prefix = [0u8; 4];
        prefix.copy_from_slice(&okm[16..]);
        Direction { cipher, prefix, aad_byte }
    }

    fn aad(&self, header: &[u8]) -> Vec<u8> {
        let mut a = Vec::with_capacity(AAD_NAMESPACE.len() + 1 + HEADER_LEN + AAD_CONTEXT.len());
        a.extend_from_slice(AAD_NAMESPACE);
        a.push(self.aad_byte);
        a.extend_from_slice(header);
        a.extend_from_slice(AAD_CONTEXT);
        a
    }
}

/// The keys and counters of one connection's `rpc1` session. Not thread-safe: serialise `seal` with the socket write,
/// because the peer refuses a counter that arrives out of order.
pub struct Session {
    session_id: [u8; 16],
    send: Direction,
    recv: Direction,
    pub(crate) send_counter: u64,
    last_received: u64,
}

impl Session {
    pub fn new(secret: &[u8; 48], role: Role) -> Session {
        let (send, recv) = match role {
            Role::Device => (S2C, C2S),
            Role::Client => (C2S, S2C),
        };
        let mut session_id = [0u8; 16];
        session_id.copy_from_slice(&secret[..16]);
        Session {
            session_id,
            send: Direction::derive(secret, send),
            recv: Direction::derive(secret, recv),
            send_counter: 0,
            last_received: 0,
        }
    }

    /// The `rpc1:` line (without CRLF) for one message of 1 to 2,097,152 bytes.
    pub fn seal(&mut self, plaintext: &str) -> Result<String, RecordError> {
        if plaintext.is_empty() || plaintext.len() > MAX_PLAINTEXT {
            return Err(RecordError::Size);
        }
        self.seal_bytes(plaintext.as_bytes())
    }

    /// Seal without the plaintext checks (tests build malformed records with it).
    pub(crate) fn seal_bytes(&mut self, plaintext: &[u8]) -> Result<String, RecordError> {
        let counter = self.send_counter.checked_add(1).ok_or(RecordError::Size)?;
        let mut header = Vec::with_capacity(HEADER_LEN);
        header.extend_from_slice(&self.session_id);
        header.extend_from_slice(&counter.to_be_bytes());
        header.extend_from_slice(&self.send.prefix);
        header.extend_from_slice(&counter.to_be_bytes());
        let aad = self.send.aad(&header);
        let sealed = self
            .send
            .cipher
            .encrypt(Nonce::from_slice(&header[24..]), Payload { msg: plaintext, aad: &aad })
            .map_err(|_| RecordError::Size)?;
        self.send_counter = counter;
        header.extend_from_slice(&sealed);
        Ok(format!("{PREFIX}{}", b64().encode(header)))
    }

    /// The message inside one `rpc1:` line (without CRLF) from the peer. A refused record leaves the session unchanged.
    pub fn open(&mut self, line: &str) -> Result<String, RecordError> {
        let body = line.strip_prefix(PREFIX).ok_or(RecordError::NotRecord)?;
        // the decoded length is known before decoding, so an over-size line is refused without allocating for it
        if body.len() / 4 * 3 > MAX_RECORD + 2 {
            return Err(RecordError::Size);
        }
        let frame = b64().decode(body).map_err(|_| RecordError::BadBase64)?;
        if b64().encode(&frame) != body {
            return Err(RecordError::BadBase64); // canonical form only
        }
        if !(MIN_RECORD..=MAX_RECORD).contains(&frame.len()) {
            return Err(RecordError::Size);
        }
        let header = &frame[..HEADER_LEN];
        if header[..16] != self.session_id {
            return Err(RecordError::WrongSession);
        }
        let counter_bytes = &header[16..24];
        if header[24..28] != self.recv.prefix || &header[28..36] != counter_bytes {
            return Err(RecordError::BadNonce);
        }
        let counter = u64::from_be_bytes(counter_bytes.try_into().expect("8 bytes"));
        if counter <= self.last_received {
            return Err(RecordError::Replay);
        }
        let aad = self.recv.aad(header);
        let plain = self
            .recv
            .cipher
            .decrypt(Nonce::from_slice(&header[24..]), Payload { msg: &frame[HEADER_LEN..], aad: &aad })
            .map_err(|_| RecordError::Tag)?;
        if plain.is_empty() {
            return Err(RecordError::Size); // plaintext is 1 to 2,097,152 bytes in both directions
        }
        let text = String::from_utf8(plain).map_err(|_| RecordError::Utf8)?;
        if text.contains('\0') {
            return Err(RecordError::Nul);
        }
        self.last_received = counter;
        Ok(text)
    }
}
