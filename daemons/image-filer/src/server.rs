// SPDX-License-Identifier: GPL-3.0-or-later
//! The TCP loop on 4801: a thread per connection under a connection cap, one `LineReader` per connection,
//! replies streamed in 64 KiB chunks, an idle close like stock's 15 seconds.
use crate::methods::{self, Body, Env, Response};
use crate::protocol::{self, LineReader, ReplyKind};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Options {
    pub max_connections: usize,
    /// A connection with no request for this long is closed (stock: 15 s).
    pub idle: Duration,
    /// When true, a loopback client is never closed for being idle (local tools keep a connection open).
    pub loopback_exempt: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { max_connections: 16, idle: Duration::from_secs(15), loopback_exempt: true }
    }
}

/// A plain bind: if another process is already listening on the port this fails rather than sharing it
/// (Linux refuses a second listener even with `SO_REUSEADDR`, which std sets only to skip `TIME_WAIT`).
pub fn bind(addr: &str) -> io::Result<TcpListener> {
    TcpListener::bind(addr)
}

/// Releases a connection slot when the connection's thread ends, however it ends.
struct Slot(Arc<AtomicUsize>);
impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

const CHUNK: usize = 64 * 1024;
/// A client that stops reading for this long loses its connection (its thread must not be held forever).
const WRITE_TIMEOUT: Duration = Duration::from_secs(60);

fn send(stream: &mut TcpStream, resp: Response) -> io::Result<()> {
    stream.write_all(&resp.header)?;
    match resp.body {
        Body::Bytes(b) => stream.write_all(&b),
        Body::File { mut file, len } => {
            let mut left = len;
            let mut buf = vec![0u8; CHUNK];
            while left > 0 {
                let want = left.min(CHUNK as u64) as usize;
                let n = file.read(&mut buf[..want])?;
                if n == 0 {
                    // The file shrank after the header promised `len` bytes: the only honest thing left is to hang up.
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "file shrank while sending"));
                }
                stream.write_all(&buf[..n])?;
                left -= n as u64;
            }
            Ok(())
        }
    }
}

fn connection(mut stream: TcpStream, env: &Env, idle: Option<Duration>) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(idle);
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let mut reader = LineReader::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = match stream.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return, // idle timeout, reset, anything else
        };
        for line in reader.feed(&buf[..n]) {
            let resp = match protocol::parse(&line) {
                Ok(parsed) => methods::handle(env, &parsed),
                Err(protocol::Rejected::Error { id, text }) => {
                    let reply = protocol::text_reply(ReplyKind::TextError, id, text);
                    let (header, payload) = reply.split_at(80);
                    Response { header: header.try_into().unwrap_or([0; 80]), body: Body::Bytes(payload.to_vec()) }
                }
            };
            if send(&mut stream, resp).is_err() {
                return;
            }
        }
    }
}

fn serve_until(listener: TcpListener, env: Arc<Env>, opts: Options, stop: Arc<AtomicBool>) {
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
        if active.fetch_add(1, Ordering::SeqCst) >= opts.max_connections {
            active.fetch_sub(1, Ordering::SeqCst);
            continue; // dropped: the client sees the connection close
        }
        let slot = Slot(active.clone());
        let env = env.clone();
        let idle = if opts.loopback_exempt && peer.ip().is_loopback() { None } else { Some(opts.idle) };
        let spawned = std::thread::Builder::new().spawn(move || {
            let _slot = slot;
            connection(stream, &env, idle);
        });
        if spawned.is_err() {
            crate::warn_once("spawn", "cannot start a connection thread; refusing connections until memory frees");
        }
    }
}

/// Serve until the process ends.
pub fn serve(listener: TcpListener, env: Arc<Env>, opts: Options) {
    serve_until(listener, env, opts, Arc::new(AtomicBool::new(false)));
}

/// A running server for tests: stops accepting and joins on drop.
pub struct Running {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub fn spawn(listener: TcpListener, env: Arc<Env>, opts: Options) -> io::Result<Running> {
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    let thread = std::thread::spawn(move || serve_until(listener, env, opts, s));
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
