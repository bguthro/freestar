// SPDX-License-Identifier: GPL-3.0-or-later
//! The serial bridge: raw bytes on TCP 4030 to and from the mount line, and the two-method control table on 4040
//! (`set_settings`, `disconnect`). Spec: `spec/guider/serial-bridge.md`; design: `docs/superpowers/specs/2026-12-07-serial-bridge-parked.md`.
//!
//! Admission is a setting. `Open` (default) accepts any client, so any LAN client can write to the mount's motor
//! controller: say so wherever it is documented. `Signed` is not built yet and **fails closed**: no 4030 client is
//! accepted. The line is never reconfigured on open; only `set_settings` is meant to change it.
use crate::mount::Mount;
use crate::protocol::Request;
use crate::server::{Failure, Handler, Hub, Success};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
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
    clients: Mutex<Vec<(u64, TcpStream)>>,
    next_id: std::sync::atomic::AtomicU64,
    settings: Mutex<LineSettings>,
    /// Settings a client asked for that were accepted but not applied (the daemon fixes the line at 115200 8N1 when it opens the
    /// device, see `mount::configure_line`, and does not change it on request): spec R6 says
    /// the reply is still 0, so this is how a test or the journal can tell.
    pub unapplied: Mutex<Vec<LineSettings>>,
}

impl Bridge {
    pub fn new(mount: Arc<Mount>, admission: Admission) -> Arc<Bridge> {
        Arc::new(Bridge { mount, admission, clients: Mutex::new(Vec::new()), next_id: Default::default(), settings: Mutex::default(), unapplied: Mutex::default() })
    }

    pub fn settings(&self) -> LineSettings {
        self.settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn broadcast(&self, bytes: &[u8]) {
        let mut clients = self.clients.lock().unwrap_or_else(|e| e.into_inner());
        clients.retain_mut(|(_, c)| c.write_all(bytes).is_ok());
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

fn client(mut stream: TcpStream, bridge: Arc<Bridge>) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let Ok(copy) = stream.try_clone() else { return };
    let id = bridge.next_id.fetch_add(1, Ordering::Relaxed);
    bridge.clients.lock().unwrap_or_else(|e| e.into_inner()).push((id, copy));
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
    bridge.clients.lock().unwrap_or_else(|e| e.into_inner()).retain(|(i, _)| *i != id);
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
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    if b1.admission == Admission::Signed || b1.client_count() >= max_clients {
                        continue; // closed at accept: signed admission is not built, so it refuses everyone
                    }
                    let b = b1.clone();
                    let _ = std::thread::Builder::new().spawn(move || client(stream, b));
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

impl Handler for Control {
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
