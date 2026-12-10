// SPDX-License-Identifier: GPL-3.0-or-later
//! The 4706 loop, modelled on the guider's: a thread per connection under a cap, one `LineReader` each, requests
//! answered one at a time in arrival order. Replies go only to the asker; events go to every connection through the
//! `Broadcaster`, under the same per-connection writer lock, so lines never interleave. Nothing is sent on connect.
//!
//! Until seeding is done (`ready` false) every connection is closed unanswered as soon as it is accepted: the front
//! treats that as `freestar-system` lost and sends the client's requests to stock instead.
//!
//! Dispatch is by the classification: `answer` and `write_through` methods go to their registered handler (103
//! "not built" when none is), `refuse` methods get their stock refusal, and anything else, which the front should never
//! send here, gets the stock "method not found" reply. Logs method names only, never bodies.
use crate::classification::{Classification, Disposition};
use crate::protocol::{self, Line, LineReader};
use crate::state::State;
use crate::stock::StockClient;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

/// A handler's answer: the `result`, or the error `code` and text. `OkThen` is a `result` followed by events: the
/// server writes the reply to the asker first, then sends each event to every connection through the `Broadcaster`.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Ok(Value),
    OkThen(Value, Vec<Value>),
    Err { code: i64, error: String },
}

/// Answers one method. Called one request at a time per connection. An event that must follow the reply goes in
/// `Reply::OkThen`; one sent through `ctx.events` from inside `call` goes out before the reply.
pub trait Handler: Send + Sync {
    fn call(&self, method: &str, params: Option<&Value>, ctx: &Ctx) -> Reply;
}

/// What a handler may use.
pub struct Ctx {
    pub state: Arc<Mutex<State>>,
    pub stock: StockClient,
    pub events: Broadcaster,
}

const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

type Writer = Arc<Mutex<TcpStream>>;

#[derive(Default)]
struct Clients {
    next: AtomicU64,
    list: Mutex<Vec<(u64, Writer)>>,
}

/// Every open connection's write half, so an event reaches all of them.
#[derive(Clone, Default)]
pub struct Broadcaster(Arc<Clients>);

impl Broadcaster {
    pub fn new() -> Broadcaster {
        Broadcaster::default()
    }

    fn add(&self, s: TcpStream) -> (u64, Writer) {
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        let w = Arc::new(Mutex::new(s));
        self.0.list.lock().unwrap_or_else(|e| e.into_inner()).push((id, w.clone()));
        (id, w)
    }

    fn remove(&self, id: u64) {
        self.0.list.lock().unwrap_or_else(|e| e.into_inner()).retain(|(i, _)| *i != id);
    }

    /// Sends one event line (`Event`, then `Timestamp`, then the event's members) to every connection; one that
    /// cannot take it is dropped. `event` must be an object with a string `Event`, or nothing is sent.
    pub fn send(&self, event: Value) {
        let Some(line) = protocol::event_line(&event) else {
            crate::warn_once("event-shape", "an event without a string Event member was not sent");
            return;
        };
        let snapshot: Vec<_> = self.0.list.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for (id, w) in snapshot {
            let ok = w.lock().map(|mut s| s.write_all(line.as_bytes()).is_ok()).unwrap_or(false);
            if !ok {
                self.remove(id);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.0.list.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

type Table = HashMap<String, Arc<dyn Handler>>;

fn table() -> &'static RwLock<Table> {
    static TABLE: std::sync::OnceLock<RwLock<Table>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Registers the handler for `name` in the process-wide table `Router::from_registry` reads. A later registration
/// of the same name replaces the earlier one.
pub fn register(name: &str, h: Box<dyn Handler>) {
    table().write().unwrap_or_else(|e| e.into_inner()).insert(name.to_owned(), Arc::from(h));
}

/// Dispatches requests by the classification to the handlers.
pub struct Router {
    cls: Arc<Classification>,
    handlers: Table,
}

impl Router {
    /// No handlers: every `answer` and `write_through` method is "not built".
    pub fn new(cls: Arc<Classification>) -> Router {
        Router { cls, handlers: HashMap::new() }
    }

    /// The handlers registered so far (`register`).
    pub fn from_registry(cls: Arc<Classification>) -> Router {
        Router { cls, handlers: table().read().unwrap_or_else(|e| e.into_inner()).clone() }
    }

    pub fn with(mut self, name: &str, h: Box<dyn Handler>) -> Router {
        self.handlers.insert(name.to_owned(), Arc::from(h));
        self
    }

    /// The framed reply line to one request line, without the events that follow it (see `answer_line_events`).
    pub fn answer_line(&self, line: &[u8], ctx: &Ctx) -> String {
        self.answer_line_events(line, ctx).0
    }

    /// The framed reply line to one request line (an object for an object, an array for a batch), and the events
    /// to send after it is written, in order.
    pub fn answer_line_events(&self, line: &[u8], ctx: &Ctx) -> (String, Vec<Value>) {
        match protocol::parse_value(line) {
            Err(e) => (protocol::dispatcher_error(&e), Vec::new()),
            Ok(Value::Array(a)) if a.is_empty() => (protocol::dispatcher_error(&protocol::ProtoError::InvalidId), Vec::new()),
            Ok(Value::Array(a)) => {
                let mut events = Vec::new();
                let parts: Vec<String> = a.iter().map(|v| self.answer_one(v, ctx, &mut events)).collect();
                (protocol::frame(format!("[{}]", parts.join(","))), events)
            }
            Ok(v) => {
                let mut events = Vec::new();
                let body = self.answer_one(&v, ctx, &mut events);
                (protocol::frame(body), events)
            }
        }
    }

    /// One reply object, unframed; a handler's post-reply events are appended to `events`.
    fn answer_one(&self, v: &Value, ctx: &Ctx, events: &mut Vec<Value>) -> String {
        let req = match protocol::request_of(v) {
            Ok(r) => r,
            Err(e) => return protocol::dispatcher_body(&e),
        };
        let (m, id) = (req.method.as_str(), &req.id);
        let not_found = || protocol::err_body(m, id, self.cls.not_found.0, &self.cls.not_found.1);
        match self.cls.get(m) {
            None => {
                // one line per process, not per name: the key set stays bounded
                crate::warn_once("unknown", &format!("{m} is not in the classification; answered method not found (logged once)"));
                not_found()
            }
            Some(Disposition::Stock) | Some(Disposition::Front) => {
                crate::warn_once("misrouted", &format!("{m} belongs to stock or the front, not here; answered method not found (logged once)"));
                not_found()
            }
            Some(Disposition::Refuse { code, error }) => protocol::err_body(m, id, *code, error),
            Some(Disposition::Answer) | Some(Disposition::WriteThrough { .. }) => match self.handlers.get(m) {
                None => protocol::err_body(m, id, 103, "not built"),
                Some(h) => match h.call(m, req.params.as_ref(), ctx) {
                    Reply::Ok(result) => protocol::ok_body(m, id, &result.to_string()),
                    Reply::OkThen(result, evs) => {
                        events.extend(evs);
                        protocol::ok_body(m, id, &result.to_string())
                    }
                    Reply::Err { code, error } => protocol::err_body(m, id, code, &error),
                },
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    /// The front opens one connection per outside client (at most 8); room for those and a few local tools.
    pub max_connections: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options { max_connections: 16 }
    }
}

pub fn bind(addr: &str) -> io::Result<TcpListener> {
    TcpListener::bind(addr)
}

struct Slot(Arc<AtomicUsize>);
impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn connection(stream: TcpStream, router: &Router, ctx: &Ctx) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let Ok(mut rd) = stream.try_clone() else { return };
    let (id, writer) = ctx.events.add(stream);
    let mut reader = LineReader::new();
    let mut buf = [0u8; 8192];
    'outer: loop {
        let n = match rd.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        for line in reader.feed(&buf[..n]) {
            let (reply, events) = match line {
                Line::Oversize => (protocol::dispatcher_error(&protocol::ProtoError::Parse("request too long".into())), Vec::new()),
                Line::Ok(bytes) => router.answer_line_events(&bytes, ctx),
            };
            let ok = writer.lock().map(|mut w| w.write_all(reply.as_bytes()).is_ok()).unwrap_or(false);
            if !ok {
                break 'outer;
            }
            // the reply is written and its lock released: now the events, to every connection
            for e in events {
                ctx.events.send(e);
            }
        }
    }
    ctx.events.remove(id);
}

fn serve_until(listener: TcpListener, router: Arc<Router>, ctx: Arc<Ctx>, ready: Arc<AtomicBool>, opts: Options, stop: Arc<AtomicBool>) {
    let _ = listener.set_nonblocking(true);
    let active = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::Relaxed) {
        let stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        let _ = stream.set_nonblocking(false);
        if !ready.load(Ordering::SeqCst) {
            // still seeding: refuse by closing, so the front falls back to stock
            let _ = stream.shutdown(Shutdown::Both);
            continue;
        }
        if active.fetch_add(1, Ordering::SeqCst) >= opts.max_connections {
            active.fetch_sub(1, Ordering::SeqCst);
            crate::warn_once("cap", "connection cap reached; closing new connections");
            continue;
        }
        let slot = Slot(active.clone());
        let (r, c) = (router.clone(), ctx.clone());
        let spawned = std::thread::Builder::new().spawn(move || {
            let _slot = slot;
            connection(stream, &r, &c);
        });
        if spawned.is_err() {
            crate::warn_once("spawn", "cannot start a connection thread; refusing connections until memory frees");
        }
    }
}

/// Serve until the process ends.
pub fn serve(listener: TcpListener, router: Arc<Router>, ctx: Arc<Ctx>, ready: Arc<AtomicBool>, opts: Options) {
    serve_until(listener, router, ctx, ready, opts, Arc::new(AtomicBool::new(false)));
}

/// A running server for tests: stops accepting and joins on drop.
pub struct Running {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub fn spawn(listener: TcpListener, router: Arc<Router>, ctx: Arc<Ctx>, ready: Arc<AtomicBool>, opts: Options) -> io::Result<Running> {
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    let thread = std::thread::spawn(move || serve_until(listener, router, ctx, ready, opts, s));
    Ok(Running { addr, stop, thread: Some(thread) })
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
