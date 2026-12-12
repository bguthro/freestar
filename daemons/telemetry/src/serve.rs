use crate::Registry;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

const MAX_REQUEST: usize = 4096;
const MAX_CLIENTS: usize = 16;
const TIMEOUT: Duration = Duration::from_secs(1);

/// Binds `addr` and answers `GET /metrics` on a thread of its own. Each client gets a short-lived thread with read and write
/// timeouts, so a silent or stuck client costs one thread for about a second and never holds up the daemon or the next scrape.
pub fn serve(registry: Arc<Registry>, addr: &str) -> std::io::Result<SocketAddr> {
    let listener = TcpListener::bind(addr)?;
    let bound = listener.local_addr()?;
    let active = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if active.fetch_add(1, SeqCst) >= MAX_CLIENTS {
                active.fetch_sub(1, SeqCst);
                continue; // over the cap: drop the connection
            }
            let (registry, active) = (registry.clone(), active.clone());
            std::thread::spawn(move || {
                let _ = answer(stream, &registry);
                active.fetch_sub(1, SeqCst);
            });
        }
    });
    Ok(bound)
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

fn answer(mut s: TcpStream, registry: &Registry) -> std::io::Result<()> {
    s.set_read_timeout(Some(TIMEOUT))?;
    s.set_write_timeout(Some(TIMEOUT))?;
    let mut buf = [0u8; MAX_REQUEST];
    let mut len = 0;
    while len < MAX_REQUEST && !buf[..len].windows(4).any(|w| w == b"\r\n\r\n") {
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
        ("GET", "/metrics") => ("200 OK", "Content-Type: text/plain; version=0.0.4\r\n", registry.render()),
        ("GET", _) => ("404 Not Found", "", String::new()),
        _ => ("405 Method Not Allowed", "Allow: GET\r\n", String::new()),
    };
    write!(s, "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}
