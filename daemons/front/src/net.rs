// SPDX-License-Identifier: GPL-3.0-or-later
//! Sockets around `ClientSession`: one accept loop, a client cap, and per client one loopback connection to the imager
//! with a reader thread for each side. Closing either side shuts both down, and the client's slot is held until both
//! readers have finished. Logs peer addresses and close reasons, never line contents.
use crate::config::Config;
use crate::session::{ClientSession, Out};
use rsa::RsaPublicKey;
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The longest line either side may send, without its CRLF: the largest `rpc1:` record (a 2,097,204-byte decoded record
/// in base64). A longer line closes the connection.
pub const MAX_LINE: usize = 5 + 4 * 2_097_204_usize.div_ceil(3);

/// How long the imager may take to accept the loopback connection.
const UPSTREAM_CONNECT: Duration = Duration::from_secs(2);
/// A write that makes no progress for this long (a peer that stopped reading) closes the connection.
const WRITE_STALL: Duration = Duration::from_secs(30);

pub struct ServeOptions {
    /// An unverified client that sends no complete line for this long is closed. Verified sessions never idle out.
    pub unverified_idle: Duration,
}

impl Default for ServeOptions {
    fn default() -> Self {
        ServeOptions { unverified_idle: Duration::from_secs(15) }
    }
}

pub fn serve(listener: TcpListener, cfg: Config, key: Arc<RsaPublicKey>) -> io::Result<()> {
    serve_with(listener, cfg, key, ServeOptions::default())
}

/// A counted slot (a client, or a refused client being drained), released when dropped.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Accepts clients for ever. Each holds a slot from accept until both of its connections are closed; one past
/// `cfg.max_clients` gets the stock connection-limit Alert and is closed.
pub fn serve_with(listener: TcpListener, cfg: Config, key: Arc<RsaPublicKey>, opts: ServeOptions) -> io::Result<()> {
    let active = Arc::new(AtomicUsize::new(0));
    let drainers = Arc::new(AtomicUsize::new(0));
    let idle = opts.unverified_idle;
    for conn in listener.incoming() {
        let client = match conn {
            Ok(c) => c,
            Err(e) => {
                // out of descriptors and the like: do not spin
                crate::warn_once("accept", &format!("accept failed: {e}"));
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let peer = client.peer_addr().map_or_else(|_| "unknown peer".to_owned(), |p| p.to_string());
        if active.fetch_add(1, Ordering::SeqCst) >= cfg.max_clients {
            active.fetch_sub(1, Ordering::SeqCst);
            eprintln!("freestar-front: {peer} refused: {} clients already connected", cfg.max_clients);
            refuse(client, &drainers);
            continue;
        }
        let slot = Slot(active.clone());
        let (upstream, key) = (cfg.upstream, key.clone());
        let spawned = std::thread::Builder::new().name("front-client".into()).spawn(move || {
            let reason = relay(client, upstream, key, idle);
            eprintln!("freestar-front: {peer} closed: {reason}");
            drop(slot);
        });
        if let Err(e) = spawned {
            eprintln!("freestar-front: no thread for a client: {e}");
        }
    }
    Ok(())
}

/// How long, and how many bytes, a refused client's input is read and dropped after the Alert.
const REFUSE_DRAIN: Duration = Duration::from_secs(1);
const REFUSE_DRAIN_BYTES: usize = 64 * 1024;
/// Refused clients being drained at once; past this, a refusal closes at once.
const REFUSE_DRAINERS: usize = 4;

/// The stock connection-limit event (seestar-spec `spec/control/session-handshake.md` R4), then close. The app speaks
/// as soon as it connects; closing with its request unread would send a reset, which on Linux can discard the Alert
/// before the app reads it. So the write side is shut (a FIN after the Alert) and the input drained briefly, off the
/// accept thread, before the socket is dropped.
fn refuse(mut client: TcpStream, drainers: &Arc<AtomicUsize>) {
    let alert = format!(
        "{{\"Event\":\"Alert\",\"Timestamp\":\"{}\",\"code\":429,\"Type\":\"error\",\"Msg\":\"Exceed the maximum number of connections\"}}\r\n",
        crate::session::timestamp()
    );
    let _ = client.set_write_timeout(Some(Duration::from_secs(1)));
    let _ = client.write_all(alert.as_bytes());
    let _ = client.shutdown(Shutdown::Write);
    if drainers.fetch_add(1, Ordering::SeqCst) >= REFUSE_DRAINERS {
        drainers.fetch_sub(1, Ordering::SeqCst);
        return;
    }
    let slot = Slot(drainers.clone());
    let _ = std::thread::Builder::new().name("front-refuse".into()).spawn(move || {
        let _slot = slot;
        let end = Instant::now() + REFUSE_DRAIN;
        let (mut buf, mut total) = ([0u8; 4096], 0);
        while let Some(left) = end.checked_duration_since(Instant::now()).filter(|t| !t.is_zero()) {
            if client.set_read_timeout(Some(left)).is_err() {
                break;
            }
            match io::Read::read(&mut client, &mut buf) {
                Ok(0) => break,
                Ok(n) if total + n < REFUSE_DRAIN_BYTES => total += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                _ => break,
            }
        }
    });
}

/// What both reader threads share: the session and the client's writer, under one lock so sealed lines are written in
/// counter order. The first close reason wins.
struct Shared {
    session: Mutex<(ClientSession, TcpStream)>,
    reason: OnceLock<String>,
    client: TcpStream,
    upstream: TcpStream,
}

impl Shared {
    /// Records why and shuts both connections down, which ends both readers.
    fn close(&self, reason: impl Into<String>) {
        let _ = self.reason.set(reason.into());
        let _ = self.client.shutdown(Shutdown::Both);
        let _ = self.upstream.shutdown(Shutdown::Both);
    }

    /// Runs `f` on the session and writes its `ToClient` lines under the lock; returns the `ToUpstream` lines, or
    /// None once the connection is closing.
    fn step(&self, f: impl FnOnce(&mut ClientSession) -> Vec<Out>) -> Option<Vec<String>> {
        let mut guard = self.session.lock().unwrap_or_else(|e| e.into_inner());
        let (session, writer) = &mut *guard;
        let mut up = Vec::new();
        for out in f(session) {
            match out {
                Out::ToClient(line) => {
                    if let Err(e) = write_line(writer, &line) {
                        self.close(format!("client write failed: {e}"));
                        return None;
                    }
                }
                Out::ToUpstream(line) => up.push(line),
                Out::Close(why) => {
                    self.close(why);
                    return None;
                }
            }
        }
        Some(up)
    }

    fn verified(&self) -> bool {
        self.session.lock().unwrap_or_else(|e| e.into_inner()).0.verified()
    }
}

fn write_line(w: &mut TcpStream, line: &str) -> io::Result<()> {
    let mut buf = Vec::with_capacity(line.len() + 2);
    buf.extend_from_slice(line.as_bytes());
    buf.extend_from_slice(b"\r\n");
    w.write_all(&buf)
}

/// One client from accept to close; returns the close reason.
fn relay(client: TcpStream, upstream: SocketAddr, key: Arc<RsaPublicKey>, idle: Duration) -> String {
    let up = match TcpStream::connect_timeout(&upstream, UPSTREAM_CONNECT) {
        Ok(u) => u,
        Err(e) => {
            let _ = client.shutdown(Shutdown::Both);
            return format!("imager unreachable: {e}");
        }
    };
    let clones = (|| Ok::<_, io::Error>((client.try_clone()?, client.try_clone()?, up.try_clone()?, up.try_clone()?)))();
    let Ok((client_r, client_w, up_r, mut up_w)) = clones else {
        let _ = client.shutdown(Shutdown::Both);
        let _ = up.shutdown(Shutdown::Both);
        return "cannot clone sockets".to_owned();
    };
    for s in [&client, &up] {
        let _ = s.set_nodelay(true);
        let _ = s.set_write_timeout(Some(WRITE_STALL));
    }
    let shared = Arc::new(Shared {
        session: Mutex::new((ClientSession::new(key), client_w)),
        reason: OnceLock::new(),
        client,
        upstream: up,
    });

    let sh = shared.clone();
    let upstream_reader = std::thread::Builder::new().name("front-upstream".into()).spawn(move || {
        let mut r = BufReader::new(up_r);
        let mut line = Vec::new();
        loop {
            match read_line(&mut r, &mut line, None) {
                Ok(true) => {
                    let text = String::from_utf8_lossy(&line);
                    if sh.step(|s| s.from_upstream(&text)).is_none() {
                        break;
                    }
                }
                Ok(false) => break sh.close("imager closed"),
                Err(e) => break sh.close(format!("imager read: {e}")),
            }
        }
    });
    if upstream_reader.is_err() {
        shared.close("no thread for the imager side");
    }

    // the client side, on this thread
    let mut r = BufReader::new(client_r);
    let mut line = Vec::new();
    loop {
        let deadline = (!shared.verified()).then(|| Instant::now() + idle);
        match read_line(&mut r, &mut line, deadline) {
            Ok(true) => {
                let text = String::from_utf8_lossy(&line);
                // imager writes happen outside the lock: only this thread writes there, so their order holds, and a
                // stalled imager cannot hold up lines sealed toward the client
                let Some(up) = shared.step(|s| s.from_client(&text)) else { break };
                if let Some(e) = up.iter().find_map(|l| write_line(&mut up_w, l).err()) {
                    break shared.close(format!("imager write failed: {e}"));
                }
            }
            Ok(false) => break shared.close("client closed"),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                break shared.close("idle before verification")
            }
            Err(e) => break shared.close(format!("client read: {e}")),
        }
    }
    if let Ok(t) = upstream_reader {
        let _ = t.join();
    }
    shared.reason.get().cloned().unwrap_or_default()
}

/// Reads one line into `line` (its CRLF kept; the session strips it). Ok(false) at EOF, a partial line discarded. A
/// line longer than `MAX_LINE` plus CRLF is an `InvalidData` error; reaching `deadline` is a `TimedOut` error.
fn read_line(r: &mut BufReader<TcpStream>, line: &mut Vec<u8>, deadline: Option<Instant>) -> io::Result<bool> {
    line.clear();
    loop {
        let timeout = match deadline {
            None => None,
            Some(d) => match d.checked_duration_since(Instant::now()).filter(|t| !t.is_zero()) {
                Some(t) => Some(t),
                None => return Err(ErrorKind::TimedOut.into()),
            },
        };
        r.get_ref().set_read_timeout(timeout)?;
        let buf = match r.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if buf.is_empty() {
            return Ok(false);
        }
        let (take, done) = match buf.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (buf.len(), false),
        };
        line.extend_from_slice(&buf[..take]);
        r.consume(take);
        // a line may hold MAX_LINE bytes and CRLF; without its newline, at most MAX_LINE bytes and CR
        if line.len() > MAX_LINE + if done { 2 } else { 1 } {
            return Err(io::Error::new(ErrorKind::InvalidData, "line too long"));
        }
        if done {
            return Ok(true);
        }
    }
}
