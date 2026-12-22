// SPDX-License-Identifier: GPL-3.0-or-later
//! The 4400 TCP loop: a thread per connection under a cap, one `LineReader` each. Replies go only to the asker;
//! events go to every connection through the `Hub`.
use crate::protocol::{self, Line, LineReader, Request};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Options {
    pub max_connections: usize,
    /// A non-loopback connection with no bytes received for this long is closed (spec: 15 s).
    pub idle: Duration,
    /// The stock imager's loopback connection stayed open and silent for minutes, so loopback is exempt.
    pub loopback_exempt: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { max_connections: 16, idle: Duration::from_secs(15), loopback_exempt: true }
    }
}

/// Slots only loopback clients may use, so the front's own connections get in when LAN peers have filled the rest (review R26).
const LOOPBACK_RESERVE: usize = 4;

/// Whether one more connection fits: `active` are open now, `max` is the cap, and the last `reserve` slots are for loopback.
fn admit(active: usize, max: usize, reserve: usize, loopback: bool) -> bool {
    active < if loopback { max } else { max.saturating_sub(reserve.min(max / 2)) }
}

/// A method's failure: the error `code` and `error` text of the reply.
pub type Failure = (i64, String);

/// A method's success: raw result JSON, plus members some replies carry after `code` (e.g. `track_error`).
#[derive(Debug, PartialEq)]
pub struct Success {
    pub result: String,
    pub extra: Vec<(String, String)>,
}

impl Success {
    pub fn new(result: impl Into<String>) -> Success {
        Success { result: result.into(), extra: Vec::new() }
    }
    pub fn with(mut self, name: &str, raw_json: impl Into<String>) -> Success {
        self.extra.push((name.to_owned(), raw_json.into()));
        self
    }
}

/// Answers one request with raw result JSON, or fails. May emit events through the hub (before the reply).
pub trait Handler: Send + Sync {
    fn call(&self, req: &Request, hub: &Hub) -> Result<Success, Failure>;
    /// Like `call`, with the connection the request arrived on. A handler that keeps per-connection state overrides this.
    fn call_conn(&self, req: &Request, hub: &Hub, _conn: &ConnInfo) -> Result<Success, Failure> {
        self.call(req, hub)
    }
    /// The connection has closed.
    fn closed(&self, _conn: &ConnInfo) {}
}

/// Who is on the other end of a connection: a number unique to this server, and the peer's address.
#[derive(Clone, Copy, Debug)]
pub struct ConnInfo {
    pub id: u64,
    pub peer: std::net::IpAddr,
}

const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// Every open connection's write half, so an event reaches all of them.
#[derive(Default)]
pub struct Hub {
    next: AtomicU64,
    clients: Mutex<Vec<(u64, Arc<Mutex<TcpStream>>)>>,
}

impl Hub {
    pub fn new() -> Arc<Hub> {
        Arc::new(Hub::default())
    }
    fn add(&self, s: TcpStream) -> (u64, Arc<Mutex<TcpStream>>) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let w = Arc::new(Mutex::new(s));
        self.clients.lock().unwrap_or_else(|e| e.into_inner()).push((id, w.clone()));
        (id, w)
    }
    fn remove(&self, id: u64) {
        self.clients.lock().unwrap_or_else(|e| e.into_inner()).retain(|(i, _)| *i != id);
    }
    /// Send `line` to every connection; one that cannot take it is dropped.
    pub fn broadcast(&self, line: &str) {
        let snapshot: Vec<_> = self.clients.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for (id, w) in snapshot {
            let ok = w.lock().map(|mut s| s.write_all(line.as_bytes()).is_ok()).unwrap_or(false);
            if !ok {
                self.remove(id);
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn add_for_test(&self, s: TcpStream) {
        self.add(s);
    }
    pub fn len(&self) -> usize {
        self.clients.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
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

fn answer(handler: &dyn Handler, hub: &Hub, line: Line, conn: &ConnInfo) -> String {
    match line {
        Line::Oversize => protocol::dispatcher_error(&protocol::ProtoError::Parse("request too long".into())),
        Line::Ok(bytes) => match protocol::parse_line(&bytes) {
            Err(e) => protocol::dispatcher_error(&e),
            Ok(req) => match handler.call_conn(&req, hub, conn) {
                Ok(ok) => protocol::reply_ok_with(&req.method, &req.id, &ok.result, &ok.extra),
                Err((code, text)) => protocol::reply_err(&req.method, &req.id, code, &text),
            },
        },
    }
}

fn connection(stream: TcpStream, handler: &dyn Handler, hub: &Hub, idle: Option<Duration>) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(idle);
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let mut rd = match stream.try_clone() {
        Ok(r) => r,
        Err(_) => return,
    };
    let peer = stream.peer_addr().map(|a| a.ip()).unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
    let (id, writer) = hub.add(stream);
    let conn = ConnInfo { id, peer };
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
            let reply = answer(handler, hub, line, &conn);
            let ok = writer.lock().map(|mut w| w.write_all(reply.as_bytes()).is_ok()).unwrap_or(false);
            if !ok {
                break 'outer;
            }
        }
    }
    hub.remove(id);
    handler.closed(&conn);
}

fn serve_until(listener: TcpListener, handler: Arc<dyn Handler>, hub: Arc<Hub>, opts: Options, stop: Arc<AtomicBool>) {
    let _ = listener.set_nonblocking(true);
    let active = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::Relaxed) {
        let (stream, peer) = match listener.accept() {
            Ok(x) => x,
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
        if !admit(active.fetch_add(1, Ordering::SeqCst), opts.max_connections, LOOPBACK_RESERVE, peer.ip().is_loopback()) {
            active.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let slot = Slot(active.clone());
        let (h, hub) = (handler.clone(), hub.clone());
        let idle = if opts.loopback_exempt && peer.ip().is_loopback() { None } else { Some(opts.idle) };
        let spawned = std::thread::Builder::new().spawn(move || {
            let _slot = slot;
            connection(stream, h.as_ref(), &hub, idle);
        });
        if spawned.is_err() {
            crate::warn_once("spawn", "cannot start a connection thread; refusing connections until memory frees");
        }
    }
}

/// Serve until the process ends.
pub fn serve(listener: TcpListener, handler: Arc<dyn Handler>, hub: Arc<Hub>, opts: Options) {
    serve_until(listener, handler, hub, opts, Arc::new(AtomicBool::new(false)));
}

/// A running server for tests: stops accepting and joins on drop.
pub struct Running {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub fn spawn(listener: TcpListener, handler: Arc<dyn Handler>, hub: Arc<Hub>, opts: Options) -> io::Result<Running> {
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    let thread = std::thread::spawn(move || serve_until(listener, handler, hub, opts, s));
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
