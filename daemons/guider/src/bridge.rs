// SPDX-License-Identifier: GPL-3.0-or-later
//! The serial bridge: raw bytes on TCP 4030 to and from the mount line, and the two-method control table on 4040
//! (`set_settings`, `disconnect`). Spec: `spec/guider/serial-bridge.md`; design: `docs/superpowers/specs/2026-12-07-serial-bridge-parked.md`.
//!
//! Admission is a setting. `Open` (default) accepts any client, so any LAN client can write to the mount's motor
//! controller: say so wherever it is documented. `Signed` gates 4030 by source address: a client is accepted only while a
//! client at the same address has passed `get_verify_str` / `verify_client` on 4040 (SHA1withRSA over a random challenge,
//! checked against the public key in `guider.json`), and is dropped when the last such client goes away. Without a usable
//! key it **fails closed**. The line is never reconfigured on open; only `set_settings` is meant to change it.
use crate::mount::Mount;
use crate::protocol::Request;
use crate::server::{ConnInfo, Failure, Handler, Hub, Success};
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::pkcs8::DecodePublicKey;
use rsa::signature::Verifier;
use rsa::RsaPublicKey;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Admission {
    Open,
    Signed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineSettings {
    pub baudrate: i64,
    pub word_size: i64,
    pub stop_bits: i64,
    pub parity: i64,
}

impl Default for LineSettings {
    fn default() -> Self {
        // The stock bridge chapter says 9600, but the guider opens the line at 115200 (mount-serial-commands R2).
        LineSettings { baudrate: 115200, word_size: 8, stop_bits: 1, parity: 0 }
    }
}

pub struct Bridge {
    mount: Arc<Mount>,
    admission: Admission,
    /// The key a 4040 client's signature is checked against (`Signed` only). None: nobody can verify.
    key: Option<RsaPublicKey>,
    /// 4040 connections that passed `verify_client`: connection id to source address.
    verified: Mutex<HashMap<u64, IpAddr>>,
    /// The challenge last issued on each 4040 connection (cleared when used).
    challenges: Mutex<HashMap<u64, String>>,
    clients: Mutex<Vec<(u64, IpAddr, TcpStream)>>,
    next_id: std::sync::atomic::AtomicU64,
    settings: Mutex<LineSettings>,
    /// Settings a client asked for that were accepted but not applied (the daemon fixes the line at 115200 8N1 when it opens the
    /// device, see `mount::configure_line`, and does not change it on request): spec R6 says
    /// the reply is still 0, so this is how a test or the journal can tell.
    pub unapplied: Mutex<Vec<LineSettings>>,
}

impl Bridge {
    pub fn new(mount: Arc<Mount>, admission: Admission) -> Arc<Bridge> {
        Bridge::with_key(mount, admission, None)
    }

    pub fn with_key(mount: Arc<Mount>, admission: Admission, key: Option<RsaPublicKey>) -> Arc<Bridge> {
        Arc::new(Bridge {
            mount,
            admission,
            key,
            verified: Mutex::default(),
            challenges: Mutex::default(),
            clients: Mutex::new(Vec::new()),
            next_id: Default::default(),
            settings: Mutex::default(),
            unapplied: Mutex::default(),
        })
    }

    /// May a 4030 client from `ip` connect? `Open`: always. `Signed`: only while a 4040 client at that address is verified.
    pub fn admitted(&self, ip: IpAddr) -> bool {
        match self.admission {
            Admission::Open => true,
            Admission::Signed => self.verified.lock().unwrap_or_else(|e| e.into_inner()).values().any(|v| *v == ip),
        }
    }

    /// Forget a 4040 connection. When its address has no verified client left, its 4030 connections are closed.
    fn forget(&self, conn: &ConnInfo) {
        self.challenges.lock().unwrap_or_else(|e| e.into_inner()).remove(&conn.id);
        let was = self.verified.lock().unwrap_or_else(|e| e.into_inner()).remove(&conn.id);
        if let Some(ip) = was {
            if !self.admitted(ip) {
                for (_, cip, s) in self.clients.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                    if *cip == ip {
                        let _ = s.shutdown(std::net::Shutdown::Both);
                    }
                }
            }
        }
    }

    pub fn settings(&self) -> LineSettings {
        self.settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn broadcast(&self, bytes: &[u8]) {
        let mut clients = self.clients.lock().unwrap_or_else(|e| e.into_inner());
        clients.retain_mut(|(_, _, c)| c.write_all(bytes).is_ok());
    }

    /// One pass of the reader: line bytes to every client.
    pub fn pump_once(&self) {
        let bytes = self.mount.bridge_read(Duration::from_millis(10));
        if !bytes.is_empty() {
            self.broadcast(&bytes);
        }
    }

    pub fn client_count(&self) -> usize {
        self.clients.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

fn client(mut stream: TcpStream, ip: IpAddr, bridge: Arc<Bridge>) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let Ok(copy) = stream.try_clone() else { return };
    let id = bridge.next_id.fetch_add(1, Ordering::Relaxed);
    bridge.clients.lock().unwrap_or_else(|e| e.into_inner()).push((id, ip, copy));
    let mut buf = [0u8; 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if bridge.mount.bridge_write(&buf[..n]).is_err() {
                    crate::warn_once("bridge-write", "a bridge client's bytes could not be written to the mount line; dropped");
                }
            }
        }
    }
    // free the slot now: the mount speaks only when spoken to, so no later broadcast would prune it
    bridge.clients.lock().unwrap_or_else(|e| e.into_inner()).retain(|(i, _, _)| *i != id);
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

/// Running listeners for tests and `main`; stop and join on drop.
pub struct RawRunning {
    pub addr: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

pub fn spawn_raw(listener: TcpListener, bridge: Arc<Bridge>, max_clients: usize) -> std::io::Result<RawRunning> {
    let addr = listener.local_addr()?;
    listener.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let (s1, b1) = (stop.clone(), bridge.clone());
    let acceptor = std::thread::spawn(move || {
        while !s1.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, peer)) => {
                    let _ = stream.set_nonblocking(false);
                    if !b1.admitted(peer.ip()) || b1.client_count() >= max_clients {
                        continue; // closed at accept
                    }
                    let (b, ip) = (b1.clone(), peer.ip());
                    let _ = std::thread::Builder::new().spawn(move || client(stream, ip, b));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    });
    let (s2, b2) = (stop.clone(), bridge);
    let reader = std::thread::spawn(move || {
        while !s2.load(Ordering::Relaxed) {
            if b2.client_count() == 0 {
                std::thread::sleep(Duration::from_millis(20));
            } else {
                b2.pump_once();
                // a std Mutex is not fair: without this pause the reader re-takes the line before a waiting driver exchange
                std::thread::sleep(Duration::from_millis(15));
            }
        }
    });
    Ok(RawRunning { addr, stop, threads: vec![acceptor, reader] })
}

impl Drop for RawRunning {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// The 4040 control table.
pub struct Control(pub Arc<Bridge>);

fn int_member(o: &serde_json::Map<String, Value>, k: &str) -> i64 {
    o.get(k).and_then(|v| v.as_i64()).unwrap_or(-1)
}

/// The first object in `params` (the object itself, or the first element of an array).
fn first_object(params: &Value) -> Option<&serde_json::Map<String, Value>> {
    match params {
        Value::Array(a) => a.first().and_then(|v| v.as_object()),
        p => p.as_object(),
    }
}

/// A public key from PEM text: `BEGIN PUBLIC KEY` (SPKI) or `BEGIN RSA PUBLIC KEY` (PKCS#1). None for anything else.
pub fn parse_public_key(pem: &str) -> Option<RsaPublicKey> {
    RsaPublicKey::from_public_key_pem(pem).or_else(|_| RsaPublicKey::from_pkcs1_pem(pem)).ok()
}

/// 24 random bytes as base64: 32 characters, like firmware 9.75's challenge.
fn new_challenge() -> Option<String> {
    use base64::Engine;
    let mut b = [0u8; 24];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(b))
}

impl Control {
    fn get_verify_str(&self, conn: &ConnInfo) -> Result<Success, Failure> {
        if self.0.admission != Admission::Signed {
            return Err((103, "method not found".into())); // open admission has no handshake
        }
        self.0.forget(conn); // spec: get_verify_str resets the socket's verification
        let c = new_challenge().ok_or((207, "no random source".to_string()))?;
        self.0.challenges.lock().unwrap_or_else(|e| e.into_inner()).insert(conn.id, c.clone());
        Ok(Success::new(format!("{{\"str\":\"{c}\"}}")))
    }

    fn verify_client(&self, req: &Request, conn: &ConnInfo) -> Result<Success, Failure> {
        if self.0.admission != Admission::Signed {
            return Err((103, "method not found".into()));
        }
        let p = first_object(&req.params).ok_or((105, "expected object param".to_string()))?;
        let (Some(sign), Some(data)) = (p.get("sign").and_then(|v| v.as_str()), p.get("data").and_then(|v| v.as_str())) else {
            return Err((105, "sign and data must be strings".into()));
        };
        // a well-typed attempt clears the state before it checks anything, and a challenge is good for one attempt
        let issued = self.0.challenges.lock().unwrap_or_else(|e| e.into_inner()).remove(&conn.id);
        self.0.forget(conn);
        if issued.as_deref() != Some(data) || !self.0.signature_ok(data, sign) {
            return Err((207, "verify failed".into()));
        }
        self.0.verified.lock().unwrap_or_else(|e| e.into_inner()).insert(conn.id, conn.peer);
        Ok(Success::new("0"))
    }
}

impl Bridge {
    fn signature_ok(&self, data: &str, sign_b64: &str) -> bool {
        use base64::Engine;
        let Some(key) = self.key.clone() else {
            crate::warn_once("signed-nokey", "admission is \"signed\" but guider.json has no usable \"public_key\": no client can verify");
            return false;
        };
        let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(sign_b64.trim()) else { return false };
        let Ok(sig) = Signature::try_from(raw.as_slice()) else { return false };
        VerifyingKey::<sha1::Sha1>::new(key).verify(data.as_bytes(), &sig).is_ok()
    }
}

impl Handler for Control {
    fn call_conn(&self, req: &Request, hub: &Hub, conn: &ConnInfo) -> Result<Success, Failure> {
        match req.method.as_str() {
            "get_verify_str" => self.get_verify_str(conn),
            "verify_client" => self.verify_client(req, conn),
            _ => self.call(req, hub),
        }
    }

    fn closed(&self, conn: &ConnInfo) {
        self.0.forget(conn);
    }

    fn call(&self, req: &Request, _hub: &Hub) -> Result<Success, Failure> {
        match req.method.as_str() {
            "set_settings" => {
                let params = match &req.params {
                    Value::Array(a) => a.first().cloned().unwrap_or(Value::Null),
                    p => p.clone(),
                };
                let setting = params.get("setting").and_then(|s| s.as_object()).ok_or((107, "expected object param".to_string()))?;
                let mut cur = self.0.settings.lock().unwrap_or_else(|e| e.into_inner());
                let mut next = cur.clone();
                for (slot, k) in [(&mut next.baudrate, "baudrate"), (&mut next.word_size, "word_size"), (&mut next.stop_bits, "stop_bits"), (&mut next.parity, "parity")] {
                    let v = int_member(setting, k);
                    if v >= 0 {
                        *slot = v;
                    }
                }
                if next != *cur {
                    self.0.unapplied.lock().unwrap_or_else(|e| e.into_inner()).push(next.clone());
                    crate::warn_once("termios", "line settings stored but not applied: the line stays at the 115200 8N1 set when the device was opened");
                    *cur = next;
                }
                Ok(Success::new("0"))
            }
            "disconnect" => {
                self.0.mount.disconnect();
                Ok(Success::new("0"))
            }
            _ => Err((103, "method not found".into())),
        }
    }
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;
