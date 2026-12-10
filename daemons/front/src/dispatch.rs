// SPDX-License-Identifier: GPL-3.0-or-later
//! One client's upstream side: which of the stock imager and `freestar-system` gets each request, the write-throughs
//! waiting on stock, and the fall back to stock when `freestar-system` is unreachable or lost.
//!
//! - **Stock** requests are written to the stock imager as in stage 0.
//! - **System** requests go to `freestar-system` over one lazy loopback connection per client, opened by the first
//!   request that needs it. If it cannot be opened, or is lost, this client is routed to stock from then on, and
//!   requests `freestar-system` had not answered are sent again to stock.
//! - **Write-through** requests go to stock first, keyed by the id's JSON text. Stock's reply with that id and method is
//!   taken here: a non-zero `code` goes to the client; code 0 sends the same request to `freestar-system`, whose reply
//!   the client gets. With no reply in time the client gets the stock timeout error, and stock's late reply is dropped.
//! - A request carrying an id a write-through is waiting on is held until it completes, so the two replies cannot be
//!   swapped; requests held behind it with the same id keep their order.
//!
//! All upstream writes happen under one lock, so the lines to each target keep their order whichever thread sends them.
//! Lines for the client are returned as `Act`s and carried out by the caller after the lock is released. Logs method
//! names, counts and outcomes, never request or reply bodies.
use crate::route::{Routes, Target};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// What the caller does after a dispatch step, in order.
pub(crate) enum Act {
    /// Hand this line to the session as if the stock imager had sent it.
    Deliver(String),
    /// Close the client.
    Close(String),
    /// A new `freestar-system` connection: start its reader.
    SystemReader(TcpStream),
    /// Start this client's write-through timer (`run_timer`).
    StartTimer,
}

/// Write-throughs waiting on stock at once; one more closes the client.
const MAX_WRITE_THROUGH: usize = 8;
/// Requests held behind write-throughs; one more closes the client (room for heartbeats over a 10 s wait).
const MAX_HELD: usize = 64;
/// Requests `freestar-system` has not answered yet, kept to resend to stock if it is lost; the oldest is forgotten.
const MAX_INFLIGHT: usize = 64;
/// Timed-out write-throughs whose late stock reply is still to be dropped; the oldest is forgotten.
const MAX_LATE: usize = 16;
/// How long `freestar-system` may take to accept the loopback connection.
const SYSTEM_CONNECT: Duration = Duration::from_secs(1);

struct WriteThrough {
    text: String,
    method: String,
    id: Value,
    deadline: Instant,
}

enum System {
    Untried,
    Up(TcpStream),
    Down,
}

struct Inner {
    stock: TcpStream,
    system: System,
    /// By the id's JSON text.
    pending: HashMap<String, WriteThrough>,
    /// Held requests and their ids' JSON texts, oldest first.
    held: VecDeque<(Vec<String>, String)>,
    /// Requests sent to `freestar-system` and not yet answered: the id's JSON text and the request.
    inflight: VecDeque<(String, String)>,
    /// Timed-out write-throughs: id's JSON text and method.
    late: VecDeque<(String, String)>,
    timer: bool,
}

pub(crate) struct Dispatch {
    routes: Arc<Routes>,
    system_addr: SocketAddr,
    peer: String,
    timeout: Duration,
    inner: Mutex<Inner>,
    wake: Condvar,
    /// `pending` plus `late`: stock lines need a look only while this is non-zero.
    watching: AtomicUsize,
    closed: AtomicBool,
    /// The `freestar-system` connection, for `shutdown` without the lock.
    system_sock: Mutex<Option<TcpStream>>,
}

fn write_line(w: &mut TcpStream, line: &str) -> io::Result<()> {
    let mut buf = Vec::with_capacity(line.len() + 2);
    buf.extend_from_slice(line.as_bytes());
    buf.extend_from_slice(b"\r\n");
    w.write_all(&buf)
}

/// The JSON texts of the ids in a request or reply line: the object's, or each batch element's. Null ids are skipped.
fn ids_of(v: &Value) -> Vec<String> {
    let one = |e: &Value| e.get("id").filter(|i| !i.is_null()).map(Value::to_string);
    match v {
        Value::Array(a) => a.iter().filter_map(one).collect(),
        _ => one(v).into_iter().collect(),
    }
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

impl Dispatch {
    pub(crate) fn new(stock: TcpStream, routes: Arc<Routes>, system_addr: SocketAddr, peer: String, timeout: Duration) -> Self {
        Dispatch {
            routes,
            system_addr,
            peer,
            timeout,
            inner: Mutex::new(Inner {
                stock,
                system: System::Untried,
                pending: HashMap::new(),
                held: VecDeque::new(),
                inflight: VecDeque::new(),
                late: VecDeque::new(),
                timer: false,
            }),
            wake: Condvar::new(),
            watching: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
            system_sock: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn watch(&self, g: &Inner) {
        self.watching.store(g.pending.len() + g.late.len(), Ordering::SeqCst);
    }

    /// A request from the client, after the session's checks.
    pub(crate) fn request(&self, text: &str) -> Vec<Act> {
        let mut acts = Vec::new();
        let mut g = self.lock();
        if !g.pending.is_empty() || !g.held.is_empty() {
            let ids = ids_of(&parse(text));
            let busy = |i: &String| g.pending.contains_key(i) || g.held.iter().any(|(h, _)| h.contains(i));
            if ids.iter().any(busy) {
                if g.held.len() == MAX_HELD {
                    return vec![Act::Close("too many requests held behind a write-through".into())];
                }
                g.held.push_back((ids, text.to_owned()));
                return acts;
            }
        }
        self.send(&mut g, text, &mut acts);
        self.watch(&g);
        acts
    }

    fn send(&self, g: &mut Inner, text: &str, acts: &mut Vec<Act>) {
        let mut target = self.routes.target(text);
        if target != Target::Stock && !self.system_up(g, acts) {
            target = Target::Stock;
        }
        match target {
            Target::Stock => to_stock(g, text, acts),
            Target::System => self.to_system(g, text, acts),
            Target::WriteThrough => {
                if g.pending.len() == MAX_WRITE_THROUGH {
                    acts.push(Act::Close("too many write-throughs waiting on the imager".into()));
                    return;
                }
                let v = parse(text);
                let (id, method) = (v["id"].clone(), v["method"].as_str().unwrap_or_default().to_owned());
                let deadline = Instant::now() + self.timeout;
                g.pending.insert(id.to_string(), WriteThrough { text: text.to_owned(), method, id, deadline });
                if std::mem::replace(&mut g.timer, true) {
                    self.wake.notify_all();
                } else {
                    acts.push(Act::StartTimer);
                }
                // watched before stock can answer
                self.watch(g);
                to_stock(g, text, acts);
            }
        }
    }

    /// True if the `freestar-system` connection is up, opening it on first use.
    fn system_up(&self, g: &mut Inner, acts: &mut Vec<Act>) -> bool {
        match g.system {
            System::Up(_) => return true,
            System::Down => return false,
            System::Untried => {}
        }
        g.system = System::Down;
        if self.closed.load(Ordering::SeqCst) {
            return false;
        }
        let conn = TcpStream::connect_timeout(&self.system_addr, SYSTEM_CONNECT).and_then(|s| {
            s.set_nodelay(true)?;
            s.set_write_timeout(Some(crate::net::WRITE_STALL))?;
            Ok((s.try_clone()?, s.try_clone()?, s))
        });
        match conn {
            Ok((reader, handle, s)) => {
                *self.system_sock.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
                if self.closed.load(Ordering::SeqCst) {
                    let _ = s.shutdown(Shutdown::Both);
                    return false;
                }
                g.system = System::Up(s);
                acts.push(Act::SystemReader(reader));
                true
            }
            Err(e) => {
                eprintln!("freestar-front: {} freestar-system unreachable ({e}); this client goes to the imager", self.peer);
                false
            }
        }
    }

    fn to_system(&self, g: &mut Inner, text: &str, acts: &mut Vec<Act>) {
        let tracked = match ids_of(&parse(text)).into_iter().next() {
            Some(id) => {
                if g.inflight.len() == MAX_INFLIGHT {
                    g.inflight.pop_front();
                }
                g.inflight.push_back((id, text.to_owned()));
                true
            }
            None => false,
        };
        let System::Up(s) = &mut g.system else { return to_stock(g, text, acts) };
        if let Err(e) = write_line(s, text) {
            self.lose(g, acts, &format!("write failed: {e}"));
            if !tracked {
                to_stock(g, text, acts);
            }
        }
    }

    /// Marks `freestar-system` down for this client and resends what it had not answered to stock.
    fn lose(&self, g: &mut Inner, acts: &mut Vec<Act>, why: &str) {
        let System::Up(s) = std::mem::replace(&mut g.system, System::Down) else { return };
        let _ = s.shutdown(Shutdown::Both);
        let resend: Vec<_> = g.inflight.drain(..).collect();
        eprintln!(
            "freestar-front: {} freestar-system lost ({why}); {} unanswered requests resent to the imager, which serves this client from now on",
            self.peer,
            resend.len()
        );
        for (_, text) in resend {
            to_stock(g, &text, acts);
        }
    }

    /// The `freestar-system` connection ended (EOF or a read error).
    pub(crate) fn system_lost(&self, why: &str) -> Vec<Act> {
        let mut acts = Vec::new();
        if !self.closed.load(Ordering::SeqCst) {
            self.lose(&mut self.lock(), &mut acts, why);
        }
        acts
    }

    /// A line from `freestar-system`: answered requests are forgotten, and the line goes to the client.
    pub(crate) fn system_line(&self, line: &str) -> Vec<Act> {
        let ids = ids_of(&parse(line));
        if !ids.is_empty() {
            self.lock().inflight.retain(|(i, _)| !ids.contains(i));
        }
        vec![Act::Deliver(line.to_owned())]
    }

    /// A line from the stock imager. None: hand it to the session as usual. Some: taken here (a write-through's reply,
    /// or a late one dropped); carry out the acts instead.
    pub(crate) fn stock_line(&self, line: &str) -> Option<Vec<Act>> {
        if self.watching.load(Ordering::SeqCst) == 0 {
            return None;
        }
        let v = parse(line);
        let key = v.as_object()?.get("id").filter(|i| !i.is_null())?.to_string();
        let method = v.get("method").and_then(Value::as_str);
        let mut g = self.lock();
        let mut acts = Vec::new();
        if let Some(pos) = g.late.iter().position(|(i, m)| *i == key && Some(m.as_str()) == method) {
            g.late.remove(pos);
        } else {
            let wt = g.pending.get(&key).filter(|w| method.is_none_or(|m| m == w.method))?;
            let text = wt.text.clone();
            g.pending.remove(&key);
            if v.get("code").and_then(Value::as_i64) == Some(0) && matches!(g.system, System::Up(_)) {
                self.to_system(&mut g, &text, &mut acts);
            } else {
                acts.push(Act::Deliver(line.to_owned()));
            }
            self.drain(&mut g, &mut acts);
        }
        self.watch(&g);
        Some(acts)
    }

    /// Sends the held requests no write-through is waiting on, in order; a request behind one still held with the same
    /// id stays held.
    fn drain(&self, g: &mut Inner, acts: &mut Vec<Act>) {
        let mut blocked: HashSet<String> = g.pending.keys().cloned().collect();
        let mut keep = VecDeque::new();
        while let Some((ids, text)) = g.held.pop_front() {
            if ids.iter().any(|i| blocked.contains(i)) {
                blocked.extend(ids.iter().cloned());
                keep.push_back((ids, text));
            } else {
                self.send(g, &text, acts);
                blocked.extend(g.pending.keys().cloned());
            }
        }
        g.held = keep;
    }

    /// The write-through timer, on its own thread until `shutdown`: each write-through stock has not answered by its
    /// deadline gets the stock timeout error. `deliver` carries out the acts.
    pub(crate) fn run_timer(&self, deliver: impl Fn(Vec<Act>)) {
        let mut g = self.lock();
        loop {
            if self.closed.load(Ordering::SeqCst) {
                return;
            }
            let now = Instant::now();
            match g.pending.values().map(|w| w.deadline).min() {
                None => g = self.wake.wait(g).unwrap_or_else(|e| e.into_inner()),
                Some(d) if d > now => g = self.wake.wait_timeout(g, d - now).unwrap_or_else(|e| e.into_inner()).0,
                Some(_) => {
                    let acts = self.expire(&mut g, now);
                    drop(g);
                    deliver(acts);
                    g = self.lock();
                }
            }
        }
    }

    fn expire(&self, g: &mut Inner, now: Instant) -> Vec<Act> {
        let mut acts = Vec::new();
        let due: Vec<String> = g.pending.iter().filter(|(_, w)| w.deadline <= now).map(|(k, _)| k.clone()).collect();
        for key in due {
            let Some(w) = g.pending.remove(&key) else { continue };
            eprintln!("freestar-front: {} write-through {} timed out waiting on the imager", self.peer, w.method);
            acts.push(Act::Deliver(crate::session::error_line(&w.method, &w.id, 500, "timeout")));
            if g.late.len() == MAX_LATE {
                g.late.pop_front();
            }
            g.late.push_back((key, w.method));
        }
        self.drain(g, &mut acts);
        self.watch(g);
        acts
    }

    /// The client is closing: shuts the `freestar-system` connection and stops the timer. The caller has already shut
    /// the stock connection, so a write blocked under the lock has returned.
    pub(crate) fn shutdown(&self) {
        self.closed.store(true, Ordering::SeqCst);
        if let Some(s) = self.system_sock.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = s.shutdown(Shutdown::Both);
        }
        let _g = self.lock();
        self.wake.notify_all();
    }
}

fn to_stock(g: &mut Inner, text: &str, acts: &mut Vec<Act>) {
    if let Err(e) = write_line(&mut g.stock, text) {
        acts.push(Act::Close(format!("imager write failed: {e}")));
    }
}
