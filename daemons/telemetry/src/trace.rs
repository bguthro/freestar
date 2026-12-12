//! Spans exported as OTLP/HTTP JSON (`POST {endpoint}/v1/traces`) to a collector such as Tempo.
//!
//! Recording a span never blocks: a finished span goes into a bounded queue, and a thread of its own batches and sends it with short
//! timeouts. A full queue, an unreachable collector or a failed send drops the spans and counts them (`Tracer::dropped`). Attribute
//! keys and string values are `&'static str`, so they come from fixed sets by construction: nothing a user typed can reach a span.

use serde_json::{json, Value};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const QUEUE: usize = 2048;
const BATCH: usize = 64;
const EVERY: Duration = Duration::from_secs(2);
const NET_TIMEOUT: Duration = Duration::from_secs(2);
const FLUSH_WAIT: Duration = Duration::from_secs(3);

enum Attr {
    Int(i64),
    Str(&'static str),
}

struct Data {
    trace: [u8; 16],
    id: [u8; 8],
    parent: Option<[u8; 8]>,
    name: &'static str,
    start_ns: u64,
    end_ns: u64,
    attrs: Vec<(&'static str, Attr)>,
    error: Option<&'static str>,
}

enum Msg {
    Span(Box<Data>),
    Flush(SyncSender<()>),
}

struct Shared {
    tx: SyncSender<Msg>,
    dropped: Arc<AtomicU64>,
    random: RandomState,
    counter: AtomicU64,
}

impl Shared {
    fn next(&self) -> u64 {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let mut h = self.random.build_hasher();
        h.write_u64(self.counter.fetch_add(1, Relaxed));
        h.write_u128(nanos);
        h.finish().max(1)
    }
}

pub struct Tracer {
    shared: Arc<Shared>,
}

pub struct Span {
    shared: Arc<Shared>,
    trace: [u8; 16],
    id: [u8; 8],
    parent: Option<[u8; 8]>,
    name: &'static str,
    start_ns: u64,
    began: Instant,
    attrs: Vec<(&'static str, Attr)>,
    error: Option<&'static str>,
}

fn now_ns() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

impl Tracer {
    /// A tracer sending to `endpoint` (`http://host:port` only), or `None` when there is no endpoint or it is not that form
    /// (a warning goes to stderr for the second case). The collector is not contacted until a span is sent.
    pub fn from_endpoint(endpoint: Option<&str>, service: &'static str, who: &str) -> Option<Arc<Tracer>> {
        let endpoint = endpoint?;
        let Some(addr) = parse_endpoint(endpoint) else {
            eprintln!("{who}: traces not exported: {endpoint:?} is not http://host:port");
            return None;
        };
        let (tx, rx) = sync_channel(QUEUE);
        let dropped = Arc::new(AtomicU64::new(0));
        let counted = dropped.clone();
        std::thread::Builder::new().name("otlp-export".into()).spawn(move || run(rx, addr, service, counted)).ok()?;
        eprintln!("{who}: traces to {endpoint}");
        Some(Arc::new(Tracer { shared: Arc::new(Shared { tx, dropped, random: RandomState::new(), counter: AtomicU64::new(0) }) }))
    }

    /// A span with no parent: the start of a new trace.
    pub fn root(&self, name: &'static str) -> Span {
        let (a, b) = (self.shared.next(), self.shared.next());
        let mut trace = [0u8; 16];
        trace[..8].copy_from_slice(&a.to_be_bytes());
        trace[8..].copy_from_slice(&b.to_be_bytes());
        Span::new(self.shared.clone(), trace, None, name)
    }

    /// Sends what is queued and waits for the answer, at most three seconds.
    pub fn flush(&self) {
        let (ack, done) = sync_channel(1);
        let began = Instant::now();
        let mut msg = Msg::Flush(ack);
        loop {
            match self.shared.tx.try_send(msg) {
                Ok(()) => break,
                Err(TrySendError::Full(m)) if began.elapsed() < FLUSH_WAIT => {
                    msg = m;
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => return,
            }
        }
        let _ = done.recv_timeout(FLUSH_WAIT);
    }

    /// Spans lost to a full queue or a failed send.
    pub fn dropped(&self) -> u64 {
        self.shared.dropped.load(Relaxed)
    }
}

impl Span {
    fn new(shared: Arc<Shared>, trace: [u8; 16], parent: Option<[u8; 8]>, name: &'static str) -> Span {
        let id = shared.next().to_be_bytes();
        Span { shared, trace, id, parent, name, start_ns: now_ns(), began: Instant::now(), attrs: Vec::new(), error: None }
    }

    pub fn child(&self, name: &'static str) -> Span {
        Span::new(self.shared.clone(), self.trace, Some(self.id), name)
    }
    pub fn attr_int(&mut self, key: &'static str, v: i64) {
        self.attrs.push((key, Attr::Int(v)));
    }
    pub fn attr_str(&mut self, key: &'static str, v: &'static str) {
        self.attrs.push((key, Attr::Str(v)));
    }
    pub fn error(&mut self, message: &'static str) {
        self.error = Some(message);
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let data = Data {
            trace: self.trace,
            id: self.id,
            parent: self.parent,
            name: self.name,
            start_ns: self.start_ns,
            end_ns: self.start_ns + self.began.elapsed().as_nanos() as u64,
            attrs: std::mem::take(&mut self.attrs),
            error: self.error,
        };
        if self.shared.tx.try_send(Msg::Span(Box::new(data))).is_err() {
            self.shared.dropped.fetch_add(1, Relaxed);
        }
    }
}

/// `http://host:port` (a trailing `/` is fine) as `host:port`; port 80 when none is given.
fn parse_endpoint(endpoint: &str) -> Option<String> {
    let rest = endpoint.strip_prefix("http://")?.trim_end_matches('/');
    if rest.is_empty() || rest.contains('/') || rest.contains(' ') {
        return None;
    }
    match rest.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok() => Some(rest.to_string()),
        Some(_) => None,
        None => Some(format!("{rest}:80")),
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn encode(batch: &[Data], service: &str) -> String {
    let spans: Vec<Value> = batch
        .iter()
        .map(|d| {
            let attrs: Vec<Value> = d
                .attrs
                .iter()
                .map(|(k, v)| match v {
                    Attr::Int(i) => json!({"key": k, "value": {"intValue": i.to_string()}}),
                    Attr::Str(s) => json!({"key": k, "value": {"stringValue": s}}),
                })
                .collect();
            let mut s = json!({"traceId": hex(&d.trace), "spanId": hex(&d.id), "name": d.name, "kind": 1,
                "startTimeUnixNano": d.start_ns.to_string(), "endTimeUnixNano": d.end_ns.to_string(), "attributes": attrs});
            if let Some(p) = d.parent {
                s["parentSpanId"] = json!(hex(&p));
            }
            if let Some(m) = d.error {
                s["status"] = json!({"code": 2, "message": m});
            }
            s
        })
        .collect();
    json!({"resourceSpans": [{"resource": {"attributes": [{"key": "service.name", "value": {"stringValue": service}}]},
        "scopeSpans": [{"scope": {"name": "freestar-telemetry"}, "spans": spans}]}]})
    .to_string()
}

fn post(addr: &str, body: &str) -> std::io::Result<()> {
    let target = addr.to_socket_addrs()?.next().ok_or_else(|| std::io::Error::other("no address"))?;
    let mut s = TcpStream::connect_timeout(&target, NET_TIMEOUT)?;
    s.set_read_timeout(Some(NET_TIMEOUT))?;
    s.set_write_timeout(Some(NET_TIMEOUT))?;
    write!(s, "POST /v1/traces HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())?;
    let mut head = [0u8; 16];
    let n = s.read(&mut head)?;
    if head[..n].starts_with(b"HTTP/1.1 2") || head[..n].starts_with(b"HTTP/1.0 2") {
        Ok(())
    } else {
        Err(std::io::Error::other("collector refused the batch"))
    }
}

fn send(batch: &mut Vec<Data>, addr: &str, service: &str, dropped: &AtomicU64) {
    if batch.is_empty() {
        return;
    }
    if post(addr, &encode(batch, service)).is_err() {
        dropped.fetch_add(batch.len() as u64, Relaxed);
    }
    batch.clear();
}

fn run(rx: Receiver<Msg>, addr: String, service: &'static str, dropped: Arc<AtomicU64>) {
    let mut batch: Vec<Data> = Vec::new();
    let mut first: Option<Instant> = None;
    loop {
        let wait = first.map(|t| EVERY.saturating_sub(t.elapsed())).unwrap_or(EVERY);
        match rx.recv_timeout(wait) {
            Ok(Msg::Span(d)) => {
                first.get_or_insert_with(Instant::now);
                batch.push(*d);
                if batch.len() >= BATCH {
                    send(&mut batch, &addr, service, &dropped);
                    first = None;
                }
            }
            Ok(Msg::Flush(ack)) => {
                send(&mut batch, &addr, service, &dropped);
                first = None;
                let _ = ack.send(());
            }
            Err(RecvTimeoutError::Timeout) => {
                send(&mut batch, &addr, service, &dropped);
                first = None;
            }
            Err(RecvTimeoutError::Disconnected) => {
                send(&mut batch, &addr, service, &dropped);
                return;
            }
        }
    }
}
