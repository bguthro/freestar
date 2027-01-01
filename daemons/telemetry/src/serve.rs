use crate::Registry;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

const MAX_REQUEST: usize = 4096;
const MAX_CLIENTS: usize = 16;
const TIMEOUT: Duration = Duration::from_secs(1);
/// The whole request must arrive within this, however slowly it is sent.
const REQUEST_DEADLINE: Duration = Duration::from_secs(2);

/// Binds `addr` and answers `GET /metrics` on a thread of its own. Each client gets a short-lived thread, and a request has two seconds
/// in all to arrive (a client that drips a byte at a time is cut off too), so no client holds a slot for long or holds up the next scrape.
pub fn serve(registry: Arc<Registry>, addr: &str) -> std::io::Result<SocketAddr> {
    serve_with(Arc::new(move || registry.render()), addr)
}

/// `serve`, with the body of each scrape made by `render`.
pub(crate) fn serve_with(render: Arc<dyn Fn() -> String + Send + Sync>, addr: &str) -> std::io::Result<SocketAddr> {
    let listener = TcpListener::bind(addr)?;
    let bound = listener.local_addr()?;
    let active = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            // an accept that keeps failing (out of descriptors) must not spin a core
            let Ok(stream) = stream else {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            if active.fetch_add(1, SeqCst) >= MAX_CLIENTS {
                active.fetch_sub(1, SeqCst);
                continue; // over the cap: drop the connection
            }
            let (render, active) = (render.clone(), active.clone());
            std::thread::spawn(move || {
                // given back however the thread ends
                let _slot = Slot(active);
                let _ = answer(stream, &*render);
            });
        }
    });
    Ok(bound)
}

struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
}

/// The binaries' call: nothing for `None`; otherwise serve, and say so (or why not) on stderr. A bind failure never stops the daemon.
pub fn serve_or_warn(registry: Arc<Registry>, addr: Option<&str>, who: &str) -> Option<SocketAddr> {
    let addr = addr?;
    match serve(registry, addr) {
        Ok(bound) => {
            eprintln!("{who}: metrics on {bound}");
            Some(bound)
        }
        Err(e) => {
            eprintln!("{who}: metrics not served on {addr}: {e}");
            None
        }
    }
}

fn answer(mut s: TcpStream, render: &dyn Fn() -> String) -> std::io::Result<()> {
    s.set_write_timeout(Some(TIMEOUT))?;
    let deadline = std::time::Instant::now() + REQUEST_DEADLINE;
    let mut buf = [0u8; MAX_REQUEST];
    let mut len = 0;
    while len < MAX_REQUEST && !buf[..len].windows(4).any(|w| w == b"\r\n\r\n") {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        s.set_read_timeout(Some(left))?;
        match s.read(&mut buf[len..])? {
            0 => return Ok(()),
            n => len += n,
        }
    }
    if !buf[..len].windows(4).any(|w| w == b"\r\n\r\n") {
        return Ok(()); // no end of headers within the limit: close
    }
    let head = String::from_utf8_lossy(&buf[..len]);
    let mut line = head.lines().next().unwrap_or("").split_whitespace();
    let (method, path) = (line.next().unwrap_or(""), line.next().unwrap_or(""));
    let (status, extra, body) = match (method, path) {
        ("GET", "/metrics") => ("200 OK", "Content-Type: text/plain; version=0.0.4\r\n", render()),
        ("GET", _) => ("404 Not Found", "", String::new()),
        _ => ("405 Method Not Allowed", "Allow: GET\r\n", String::new()),
    };
    write!(s, "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}
