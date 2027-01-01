// SPDX-License-Identifier: GPL-3.0-or-later
//! One client's upstream side: which of the stock imager and `freestar-system` gets each request, the write-throughs
//! waiting on stock, and the fall back to stock when `freestar-system` is unreachable or lost.
//!
//! - **Stock** requests are written to the stock imager as in stage 0, except that a request naming a `refuse` method
//!   (alone, or as any element of a batch) never reaches stock on any path, including the fall back below: the front
//!   answers it with its refusal (`Routes::refusal`).
//! - **System** requests go to `freestar-system` over one lazy loopback connection per client, opened by the first
//!   request that needs it. While it cannot be opened, or once it is lost, this client is routed to stock, and requests
//!   `freestar-system` had not answered are sent again to stock; a later request tries it again after the timeout.
//! - **Write-through** requests go to stock first, keyed by the id's JSON text. Stock's reply with that id and method is
//!   taken here: a non-zero `code` goes to the client; code 0 sends the same request to `freestar-system`, whose reply
//!   the client gets. With no reply in time the client gets the stock timeout error, and stock's late reply is dropped.
//!   While stock still owes a reply to an earlier request with the same id and method (a stock-bound one, or a
//!   timed-out write-through), a would-be write-through goes to stock plainly, so that reply cannot be taken for its own.
//! - A request carrying an id a write-through is waiting on is held until the write-through completes, that is, until
//!   the client has its final reply (from stock, or from `freestar-system` after stock's code 0), so the replies cannot
//!   be swapped; requests held behind it with the same id keep their order.
//!
//! All upstream writes happen under one lock, so the lines to each target keep their order whichever thread sends them.
//! Lines for the client are returned as `Act`s and carried out by the caller after the lock is released. Logs method
//! names, counts and outcomes, never request or reply bodies.
use crate::route::{Backend, Routes, Target};
use std::path::PathBuf;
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
    /// After the line before it has reached the client: `freestar-system` has answered the write-through with this id
    /// and method, so it is complete (`complete`).
    Complete(String, String),
    /// After the lines before it have reached the client: send on the held requests nothing waits on (`release`).
    Release,
    /// The camera hand-over: ask the stack or view daemon (each item is its control socket and the request object) on a thread of
    /// its own, then deliver the replies; `batch` says the client sent an array and gets one back.
    /// `prelude` is asked first and silently (its replies and events are both dropped): the live view is stopped before a request that
    /// takes the camera, because the view holds the camera and would keep the stack daemon waiting.
    Camera { batch: bool, items: Vec<(PathBuf, Value)>, prelude: Vec<(PathBuf, Value)> },
}

/// Where the camera daemons are, and the flag file that turns the hand-over on for requests made while it exists.
#[derive(Debug, Clone)]
pub(crate) struct CameraPaths {
    pub flag: PathBuf,
    pub stack: PathBuf,
    pub view: PathBuf,
    pub optics: PathBuf,
    pub alpaca: PathBuf,
    pub usb: PathBuf,
}

/// The stack-routed methods that take the camera from the live view (a stack, a dark library run, an exposure, an auto-focus, a bias or flat run, a hot-pixel run).
const CAMERA_USERS: [&str; 7] = ["start_create_hpc", "iscope_start_stack", "start_create_dark", "start_single_expose", "start_exposure", "start_auto_focuse", "start_create_calib_frame"];

/// Write-throughs waiting on stock at once; one more closes the client.
const MAX_WRITE_THROUGH: usize = 8;
/// Requests held behind write-throughs; one more closes the client (room for heartbeats over a 10 s wait).
const MAX_HELD: usize = 64;
/// Requests `freestar-system` has not answered yet, kept to resend to stock if it is lost and to recognize its replies;
/// while this many wait, further ones go to stock.
const MAX_INFLIGHT: usize = 64;
/// Timed-out write-throughs whose late stock reply is still to be dropped; the oldest is forgotten.
const MAX_LATE: usize = 16;
/// Stock-bound requests of write-through methods stock has not answered yet; the oldest is forgotten.
const MAX_OUTSTANDING: usize = 64;
/// How long `freestar-system` may take to accept the loopback connection.
const SYSTEM_CONNECT: Duration = Duration::from_secs(1);

struct WriteThrough {
    text: String,
    method: String,
    id: Value,
    deadline: Instant,
    /// Stock accepted it and the request went on to `freestar-system`, which has until the (new) deadline to answer.
    at_system: bool,
}

enum System {
    Untried,
    Up(TcpStream),
    /// Unreachable or lost since then; tried again once `Dispatch::timeout` has passed.
    Down(Instant),
}

struct Inner {
    stock: TcpStream,
    system: System,
    /// By the id's JSON text.
    pending: HashMap<String, WriteThrough>,
    /// Held requests and their ids' JSON texts, oldest first.
    held: VecDeque<(Vec<String>, String)>,
    /// Requests sent to `freestar-system` and not yet answered: the JSON texts of the ids still unanswered (one for an
    /// object, each element's for a batch) and the request.
    inflight: VecDeque<(Vec<String>, String)>,
    /// Timed-out write-throughs: id's JSON text and method.
    late: VecDeque<(String, String)>,
    /// Stock-bound requests of write-through methods not yet answered: id's JSON text and method, one entry each.
    outstanding: VecDeque<(String, String)>,
    timer: bool,
}

pub(crate) struct Dispatch {
    routes: Arc<Routes>,
    system_addr: SocketAddr,
    peer: String,
    timeout: Duration,
    inner: Mutex<Inner>,
    wake: Condvar,
    /// `pending`, `late` and `outstanding`: stock lines need a look only while this is non-zero.
    watching: AtomicUsize,
    closed: AtomicBool,
    /// The `freestar-system` connection, for `shutdown` without the lock.
    system_sock: Mutex<Option<TcpStream>>,
    camera: Option<CameraPaths>,
}

fn write_line(w: &mut TcpStream, line: &str) -> io::Result<()> {
    let mut buf = Vec::with_capacity(line.len() + 2);
    buf.extend_from_slice(line.as_bytes());
    buf.extend_from_slice(b"\r\n");
    w.write_all(&buf)
}

/// The key an id is tracked under: its JSON text, except that an integer is reduced modulo 2^32, because stock keeps
/// ids in 32 bits and echoes a larger one that way (4294967299 comes back as 3). Two ids that differ by a multiple of
/// 2^32 share a key, as they do at stock.
pub(crate) fn id_key(id: &Value) -> String {
    match id {
        Value::Number(n) => match (n.as_u64(), n.as_i64()) {
            (Some(u), _) => (u % (1 << 32)).to_string(),
            (None, Some(i)) => i.rem_euclid(1 << 32).to_string(),
            _ => id.to_string(),
        },
        _ => id.to_string(),
    }
}

/// The JSON texts of the ids in a request or reply line: the object's, or each batch element's. Null ids are skipped.
fn ids_of(v: &Value) -> Vec<String> {
    let one = |e: &Value| e.get("id").filter(|i| !i.is_null()).map(id_key);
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
                outstanding: VecDeque::new(),
                timer: false,
            }),
            wake: Condvar::new(),
            watching: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
            system_sock: Mutex::new(None),
            camera: None,
        }
    }

    /// The camera hand-over's paths while its flag file exists, else None.
    pub(crate) fn handover(&self) -> Option<&CameraPaths> {
        self.camera.as_ref().filter(|c| c.flag.exists())
    }

    /// Turns on the camera hand-over's routing, which applies only while `paths.flag` exists.
    pub(crate) fn with_camera(mut self, paths: CameraPaths) -> Self {
        self.camera = Some(paths);
        self
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn watch(&self, g: &Inner) {
        self.watching.store(g.pending.len() + g.late.len() + g.outstanding.len(), Ordering::SeqCst);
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
        let handover = self.camera.as_ref().is_some_and(|c| c.flag.exists());
        let mut target = self.routes.target_with(text, handover);
        if let Target::Stack(_) = target {
            return self.camera_bound(text, acts);
        }
        if target != Target::Stock && !self.system_up(g, acts) {
            target = Target::Stock;
        }
        match target {
            Target::Stock | Target::Stack(_) => self.stock_bound(g, text, acts),
            Target::System => self.to_system(g, text, acts),
            Target::WriteThrough => {
                let v = parse(text);
                let (id, method) = (v["id"].clone(), v["method"].as_str().unwrap_or_default().to_owned());
                let key = (id_key(&id), method.clone());
                // stock still owes a reply with this id and method, which would be taken for this one's
                if g.outstanding.contains(&key) || g.late.contains(&key) {
                    return self.stock_bound(g, text, acts);
                }
                if g.pending.len() == MAX_WRITE_THROUGH {
                    acts.push(Act::Close("too many write-throughs waiting on the imager".into()));
                    return;
                }
                let deadline = Instant::now() + self.timeout;
                let wt = WriteThrough { text: text.to_owned(), method, id, deadline, at_system: false };
                g.pending.insert(key.0, wt);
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

    /// A request (or a batch of requests) the camera daemons answer: handed to the caller as one `Act::Camera`, which waits for them on a
    /// thread of its own, so a slow daemon never holds this client's other traffic.
    fn camera_bound(&self, text: &str, acts: &mut Vec<Act>) {
        let Some(paths) = &self.camera else { return };
        let path_of = |b: Backend| match b {
            Backend::Stack => paths.stack.clone(),
            Backend::View => paths.view.clone(),
            Backend::Optics => paths.optics.clone(),
            Backend::Alpaca => paths.alpaca.clone(),
            Backend::Usb => paths.usb.clone(),
        };
        let v = parse(text);
        let (batch, requests) = match v {
            Value::Array(a) => (true, a),
            one => (false, vec![one]),
        };
        let items = requests
            .into_iter()
            .filter_map(|r| self.routes.stack_backend(&r).map(|b| (path_of(b), r)))
            .collect::<Vec<_>>();
        let takes_camera = items.iter().any(|(_, r)| r.get("method").and_then(Value::as_str).is_some_and(|m| CAMERA_USERS.contains(&m)));
        let prelude = if takes_camera { vec![(paths.view.clone(), serde_json::json!({"id": 0, "method": "iscope_stop_view"}))] } else { vec![] };
        acts.push(Act::Camera { batch, items, prelude });
    }

    /// True if the `freestar-system` connection is up, opening it on first use.
    fn system_up(&self, g: &mut Inner, acts: &mut Vec<Act>) -> bool {
        match g.system {
            System::Up(_) => return true,
            System::Down(since) if since.elapsed() < self.timeout => return false,
            System::Untried | System::Down(_) => {}
        }
        g.system = System::Down(Instant::now());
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
                eprintln!("freestar-front: {} freestar-system unreachable ({e}); this client goes to the imager for now", self.peer);
                false
            }
        }
    }

    fn to_system(&self, g: &mut Inner, text: &str, acts: &mut Vec<Act>) {
        let ids = ids_of(&parse(text));
        let tracked = !ids.is_empty();
        if tracked {
            if g.inflight.len() == MAX_INFLIGHT {
                let v = parse(text);
                let first = if let Value::Array(a) = &v { a.first().unwrap_or(&Value::Null) } else { &v };
                let method = first.get("method").and_then(Value::as_str).unwrap_or("-");
                eprintln!("<7>freestar-front: {} {MAX_INFLIGHT} requests wait on freestar-system; {method} goes to the imager", self.peer);
                return self.stock_bound(g, text, acts);
            }
            g.inflight.push_back((ids, text.to_owned()));
        }
        let System::Up(s) = &mut g.system else { return self.stock_bound(g, text, acts) };
        if let Err(e) = write_line(s, text) {
            self.lose(g, acts, &format!("write failed: {e}"));
            if !tracked {
                self.stock_bound(g, text, acts);
            }
        }
    }

    /// Writes a request to stock as a plain relay, noting each element of a write-through method so its reply is not
    /// taken for a later write-through's. Every stock-bound path comes through here, so a request naming a refuse method
    /// (alone or in a batch) stops here: the front answers it with its refusal and stock never sees it. Text that does
    /// not parse is dropped here as well: the refuse filter needs the parse, so it must never reach stock (the session
    /// closes such a client before this; this is the second guard).
    fn stock_bound(&self, g: &mut Inner, text: &str, acts: &mut Vec<Act>) {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            eprintln!("<7>freestar-front: {} unparsable request bound for the imager; dropped", self.peer);
            return;
        };
        if let Some(reply) = self.routes.refusal(text) {
            eprintln!("<7>freestar-front: {} a refused method was bound for the imager; answered by the front", self.peer);
            acts.push(Act::Deliver(reply));
            return;
        }
        let elems = match &v {
            Value::Array(a) => a.iter().collect(),
            _ => vec![&v],
        };
        for e in elems {
            let Some(method) = e.get("method").and_then(Value::as_str).filter(|m| self.routes.writes_through(m)) else {
                continue;
            };
            let Some(id) = e.get("id").filter(|i| !i.is_null()) else { continue };
            if g.outstanding.len() == MAX_OUTSTANDING {
                g.outstanding.pop_front();
            }
            g.outstanding.push_back((id_key(id), method.to_owned()));
        }
        to_stock(g, text, acts);
    }

    /// Marks `freestar-system` down for this client and resends what it had not answered to stock.
    fn lose(&self, g: &mut Inner, acts: &mut Vec<Act>, why: &str) {
        let System::Up(s) = std::mem::replace(&mut g.system, System::Down(Instant::now())) else { return };
        let _ = s.shutdown(Shutdown::Both);
        let resend: Vec<_> = g.inflight.drain(..).collect();
        eprintln!(
            "freestar-front: {} freestar-system lost ({why}); {} unanswered requests resent to the imager (refused methods answered by the front), which serves this client for now",
            self.peer,
            resend.len()
        );
        for (_, text) in resend {
            self.stock_bound(g, &text, acts);
        }
        // write-throughs waiting on freestar-system were among those resent: stock's reply now goes to the client as usual
        g.pending.retain(|_, w| !w.at_system);
        self.drain(g, acts);
        self.watch(g);
    }

    /// The `freestar-system` connection ended (EOF or a read error).
    pub(crate) fn system_lost(&self, why: &str) -> Vec<Act> {
        let mut acts = Vec::new();
        if !self.closed.load(Ordering::SeqCst) {
            self.lose(&mut self.lock(), &mut acts, why);
        }
        acts
    }

    /// A line from `freestar-system`. While it is up, events (no id) go to the client, and so does a reply (an object,
    /// or an array of element replies) whose ids are all awaited; those ids are forgotten, and a reply to a write-through
    /// completes it once delivered (`Act::Complete`). Anything else is dropped: once `freestar-system` is lost, stock
    /// answers the resent requests, so a reply it had already sent must not reach the client as well.
    pub(crate) fn system_line(&self, line: &str) -> Vec<Act> {
        let v = parse(line);
        let ids = ids_of(&v);
        let mut g = self.lock();
        let drop = |why: &str| {
            let first = match &v {
                Value::Array(a) => a.first().unwrap_or(&Value::Null),
                _ => &v,
            };
            let method = first.get("method").and_then(Value::as_str).unwrap_or("-");
            let id = ids.first().map_or("-", String::as_str);
            eprintln!("<7>freestar-front: {} dropped a freestar-system line (method {method}, id {id}): {why}", self.peer);
            Vec::new()
        };
        if !matches!(g.system, System::Up(_)) {
            return drop("no longer in use for this client");
        }
        if ids.is_empty() {
            return vec![Act::Deliver(line.to_owned())];
        }
        // each id in the reply answers one occurrence, in the oldest request still waiting on it; all or nothing
        let mut waiting: Vec<Vec<String>> = g.inflight.iter().map(|(r, _)| r.clone()).collect();
        for id in &ids {
            let Some(r) = waiting.iter_mut().find(|r| r.contains(id)) else {
                return drop("not a reply to a request it was sent");
            };
            if let Some(pos) = r.iter().position(|i| i == id) {
                r.remove(pos);
            }
        }
        for ((r, _), left) in g.inflight.iter_mut().zip(waiting) {
            *r = left;
        }
        g.inflight.retain(|(r, _)| !r.is_empty());
        let mut acts = vec![Act::Deliver(line.to_owned())];
        if let (Some(id), Some(method)) = (ids.first().filter(|_| v.is_object()), v.get("method").and_then(Value::as_str)) {
            if g.pending.get(id).is_some_and(|w| w.at_system && w.method == method) {
                acts.push(Act::Complete(id.clone(), method.to_owned()));
            }
        }
        acts
    }

    /// A write-through's `freestar-system` reply has reached the client: it is complete, and what it held goes on.
    pub(crate) fn complete(&self, id: &str, method: &str) -> Vec<Act> {
        let mut acts = Vec::new();
        let mut g = self.lock();
        if g.pending.get(id).is_some_and(|w| w.at_system && w.method == method) {
            g.pending.remove(id);
            self.drain(&mut g, &mut acts);
            self.watch(&g);
        }
        acts
    }

    /// Sends on the held requests nothing waits on any more.
    pub(crate) fn release(&self) -> Vec<Act> {
        let mut acts = Vec::new();
        let mut g = self.lock();
        self.drain(&mut g, &mut acts);
        self.watch(&g);
        acts
    }

    /// A line from the stock imager. None: hand it to the session as usual. Some: taken here (a write-through's reply,
    /// or a late one dropped); carry out the acts instead.
    pub(crate) fn stock_line(&self, line: &str) -> Option<Vec<Act>> {
        if self.watching.load(Ordering::SeqCst) == 0 {
            return None;
        }
        let v = parse(line);
        let mut g = self.lock();
        let key_of = |e: &Value| {
            let id = id_key(e.get("id").filter(|i| !i.is_null())?);
            Some((id, e.get("method").and_then(Value::as_str)?.to_owned()))
        };
        if let Value::Array(a) = &v {
            // a batch's replies only settle what stock owed; batches are never written through
            for key in a.iter().filter_map(key_of) {
                take(&mut g.outstanding, &key);
            }
            self.watch(&g);
            return None;
        }
        let id = id_key(v.as_object()?.get("id").filter(|i| !i.is_null())?);
        let key = key_of(&v);
        let mut acts = Vec::new();
        if key.as_ref().is_some_and(|k| take(&mut g.late, k)) {
            // a timed-out write-through's late reply: dropped
        } else if key.as_ref().is_some_and(|k| take(&mut g.outstanding, k)) {
            // the reply to a plain stock-bound request
            self.watch(&g);
            return None;
        } else {
            let method = key.as_ref().map(|k| k.1.as_str());
            let system_up = matches!(g.system, System::Up(_));
            let room = g.inflight.len() < MAX_INFLIGHT;
            let wt = g.pending.get_mut(&id).filter(|w| !w.at_system && method.is_none_or(|m| m == w.method))?;
            if v.get("code").and_then(Value::as_i64) == Some(0) && system_up && room {
                // complete only once freestar-system's reply has reached the client (system_line, or lose); an
                // answer not in time counts as losing freestar-system (expire)
                wt.at_system = true;
                wt.deadline = Instant::now() + self.timeout;
                self.wake.notify_all();
                let text = wt.text.clone();
                self.to_system(&mut g, &text, &mut acts);
            } else {
                // stock's reply, a rejection or (freestar-system down or full) its acceptance, is final; what it held goes
                // on only once that reply has reached the client, so a held request cannot be answered first
                g.pending.remove(&id);
                acts.push(Act::Deliver(line.to_owned()));
                acts.push(Act::Release);
            }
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
        let due: Vec<String> =
            g.pending.iter().filter(|(_, w)| !w.at_system && w.deadline <= now).map(|(k, _)| k.clone()).collect();
        let system_late = g.pending.values().any(|w| w.at_system && w.deadline <= now);
        for key in due {
            let Some(w) = g.pending.remove(&key) else { continue };
            eprintln!("freestar-front: {} write-through {} timed out waiting on the imager", self.peer, w.method);
            acts.push(Act::Deliver(crate::session::error_line(&w.method, &w.id, 500, "timeout")));
            if g.late.len() == MAX_LATE {
                g.late.pop_front();
            }
            g.late.push_back((key, w.method));
        }
        if system_late {
            // freestar-system read a write-through's follow-up but did not answer in time: lost, for this client (the
            // follow-up goes to stock again, which already accepted it)
            self.lose(g, &mut acts, "no reply to a write-through in time");
            // lose drops them whenever the connection was up; never leave a past deadline behind for the timer
            g.pending.retain(|_, w| !(w.at_system && w.deadline <= now));
        }
        // held requests go on only after the timeout errors have reached the client
        acts.push(Act::Release);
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

/// Removes one entry equal to `key`; true if there was one.
fn take(list: &mut VecDeque<(String, String)>, key: &(String, String)) -> bool {
    match list.iter().position(|k| k == key) {
        Some(pos) => {
            list.remove(pos);
            true
        }
        None => false,
    }
}

#[cfg(test)]
#[path = "dispatch_tests.rs"]
mod tests;
