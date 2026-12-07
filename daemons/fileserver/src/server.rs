// SPDX-License-Identifier: GPL-3.0-or-later
//! The HTTP server: accept loop, connection pool, keep-alive, the routes. Request heads are
//! parsed by `httparse`; everything else is ours. Rule numbers are seestar-spec's
//! `spec/media/files-and-album.md`.
use crate::protocol::{self, parse_range, parse_rate_limit, Bucket, RangeSpec, CHUNK, MAX_HEAD, MAX_HEADERS};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, UNIX_EPOCH};

#[derive(Clone)]
pub struct Config {
    pub listen: SocketAddr,
    /// The image store (`/boot/Image`): downloads are served from here, read-only.
    pub image_root: PathBuf,
    /// The stock world's `/tmp` as the host sees it (`/run/freestar/stock-tmp`).
    pub tmp_root: PathBuf,
    /// Keep-alive, read and write timeout (R19: 5 s).
    pub idle: Duration,
    /// Concurrent connections served (the 9.75 worker pool: 16).
    pub max_conns: usize,
    /// Requests per connection (R19: 5).
    pub max_requests: usize,
    /// How often the rate-limit file is read again (R15: 20 s).
    pub rate_reread: Duration,
}

impl Config {
    pub fn upload_dir(&self) -> PathBuf {
        self.tmp_root.join("zwo").join("Image")
    }
    pub fn rate_file(&self) -> PathBuf {
        self.tmp_root.join("zwo").join("http_download_rate_limit")
    }
}

#[derive(Default)]
struct RateState {
    checked: Option<Instant>,
    limit: Option<u64>,
    bucket: Option<Bucket>,
}

struct Shared {
    cfg: Config,
    slots: (Mutex<usize>, Condvar),
    rate: Mutex<RateState>,
}

pub struct Handle {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Handle {
    /// Stop accepting; connections already open end on their own (their timeouts).
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr); // wake the blocking accept
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

pub fn serve(cfg: Config) -> io::Result<Handle> {
    let listener = TcpListener::bind(cfg.listen)?;
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let sh = Arc::new(Shared { cfg, slots: (Mutex::new(0), Condvar::new()), rate: Mutex::new(RateState::default()) });
    let st = stop.clone();
    let join = thread::spawn(move || accept_loop(listener, sh, st));
    Ok(Handle { addr, stop, join: Some(join) })
}

fn release(sh: &Shared) {
    let (m, cv) = &sh.slots;
    *m.lock().unwrap() -= 1;
    cv.notify_one();
}

fn accept_loop(l: TcpListener, sh: Arc<Shared>, stop: Arc<AtomicBool>) {
    loop {
        {
            // reserve a slot first: with every slot busy a new client waits in the listen backlog
            let (m, cv) = &sh.slots;
            let mut n = m.lock().unwrap();
            while *n >= sh.cfg.max_conns && !stop.load(Ordering::SeqCst) {
                n = cv.wait_timeout(n, Duration::from_millis(100)).unwrap().0;
            }
            if stop.load(Ordering::SeqCst) {
                return;
            }
            *n += 1;
        }
        match l.accept() {
            Ok((s, _)) => {
                if stop.load(Ordering::SeqCst) {
                    release(&sh);
                    return;
                }
                let sh2 = sh.clone();
                thread::spawn(move || {
                    handle_conn(s, &sh2);
                    release(&sh2);
                });
            }
            Err(_) => {
                release(&sh);
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

struct Head {
    method: String,
    path: String,
    http11: bool,
    headers: Vec<(String, String)>,
}

impl Head {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    fn wants_close(&self) -> bool {
        match self.header("connection") {
            Some(v) if v.eq_ignore_ascii_case("close") => true,
            Some(v) if v.eq_ignore_ascii_case("keep-alive") => false,
            _ => !self.http11,
        }
    }
    fn has_body(&self) -> bool {
        self.header("transfer-encoding").is_some() || self.header("content-length").is_some_and(|v| v.trim() != "0")
    }
}

enum HeadErr {
    Closed,
    TooLarge,
    Bad,
}

/// Read one request head, within `idle` of now in total: a client that dribbles it is dropped.
fn read_head(s: &mut TcpStream, buf: &mut Vec<u8>, idle: Duration) -> Result<Head, HeadErr> {
    let deadline = Instant::now() + idle;
    loop {
        if !buf.is_empty() {
            let mut hs = [httparse::EMPTY_HEADER; MAX_HEADERS];
            let mut req = httparse::Request::new(&mut hs);
            match req.parse(buf) {
                Ok(httparse::Status::Complete(n)) => {
                    if n > MAX_HEAD {
                        return Err(HeadErr::TooLarge);
                    }
                    let path = req.path.unwrap_or("");
                    if !path.starts_with('/') {
                        return Err(HeadErr::Bad);
                    }
                    let head = Head {
                        method: req.method.unwrap_or("").to_string(),
                        path: path.split('?').next().unwrap_or("").to_string(),
                        http11: req.version == Some(1),
                        headers: req.headers.iter().map(|h| (h.name.to_string(), String::from_utf8_lossy(h.value).into_owned())).collect(),
                    };
                    buf.drain(..n);
                    return Ok(head);
                }
                Ok(httparse::Status::Partial) => {
                    if buf.len() >= MAX_HEAD {
                        return Err(HeadErr::TooLarge);
                    }
                }
                Err(httparse::Error::TooManyHeaders) => return Err(HeadErr::TooLarge),
                Err(_) => return Err(HeadErr::Bad),
            }
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(HeadErr::Closed);
        }
        let _ = s.set_read_timeout(Some(deadline - now));
        let mut tmp = [0u8; 4096];
        match s.read(&mut tmp) {
            Ok(0) | Err(_) => return Err(HeadErr::Closed),
            Ok(k) => buf.extend_from_slice(&tmp[..k]),
        }
    }
}

/// Close after an early error reply without a reset: closing a socket with unread input makes the
/// peer see a reset and lose the reply, so stop sending, drain a little, then close.
fn lingering_close(s: &mut TcpStream) {
    let _ = s.shutdown(Shutdown::Write);
    let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
    let mut sink = [0u8; 8192];
    let mut total = 0usize;
    while total < (1 << 20) {
        match s.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => total += n,
        }
    }
}

fn handle_conn(mut s: TcpStream, sh: &Shared) {
    let _ = s.set_nodelay(true);
    let _ = s.set_write_timeout(Some(sh.cfg.idle));
    let mut buf: Vec<u8> = Vec::new();
    for n in 1..=sh.cfg.max_requests {
        let head = match read_head(&mut s, &mut buf, sh.cfg.idle) {
            Ok(h) => h,
            Err(HeadErr::Closed) => return,
            Err(HeadErr::TooLarge) => {
                let _ = text(&mut s, 431, "Request Header Fields Too Large", "Request header too large", false);
                return lingering_close(&mut s);
            }
            Err(HeadErr::Bad) => {
                let _ = text(&mut s, 400, "Bad Request", "Bad request", false);
                return lingering_close(&mut s);
            }
        };
        // a request that carries a body we do not read cannot share the connection
        let keep = !head.wants_close() && n < sh.cfg.max_requests && !head.has_body();
        if respond(&mut s, sh, &head, keep).is_err() || !keep {
            return;
        }
    }
}

fn write_head(s: &mut TcpStream, status: u16, reason: &str, extra: &[(&str, String)], keep: bool) -> io::Result<()> {
    let mut h = format!("HTTP/1.1 {status} {reason}\r\n");
    for (k, v) in extra {
        h.push_str(&format!("{k}: {v}\r\n"));
    }
    if !keep {
        h.push_str("Connection: close\r\n");
    }
    h.push_str("\r\n");
    s.write_all(h.as_bytes())
}

fn text(s: &mut TcpStream, status: u16, reason: &str, body: &str, keep: bool) -> io::Result<()> {
    write_head(s, status, reason, &[("Content-Type", "text/plain".into()), ("Content-Length", body.len().to_string())], keep)?;
    s.write_all(body.as_bytes())
}

fn respond(s: &mut TcpStream, sh: &Shared, head: &Head, keep: bool) -> io::Result<()> {
    match head.method.as_str() {
        "GET" | "HEAD" => download(s, sh, head, keep),
        _ => text(s, 404, "Not Found", "File not found", keep),
    }
}

fn throttle(sh: &Shared, bytes: usize) {
    let wait = {
        let mut st = sh.rate.lock().unwrap();
        let now = Instant::now();
        if st.checked.is_none_or(|t| now.duration_since(t) >= sh.cfg.rate_reread) {
            let limit = parse_rate_limit(std::fs::read(sh.cfg.rate_file()));
            if limit != st.limit {
                st.bucket = limit.map(|r| Bucket::new(r, now));
                st.limit = limit;
            }
            st.checked = Some(now);
        }
        st.bucket.as_mut().map_or(Duration::ZERO, |b| b.wait_for(bytes, now))
    };
    if !wait.is_zero() {
        thread::sleep(wait);
    }
}

/// R19a: `GET /(.*)` under the image root.
fn download(s: &mut TcpStream, sh: &Shared, head: &Head, keep: bool) -> io::Result<()> {
    let root = &sh.cfg.image_root;
    let Ok(p) = protocol::resolve(root, &head.path) else {
        return text(s, 403, "Forbidden", "Access forbidden", keep);
    };
    let Ok(md) = std::fs::metadata(&p) else {
        return text(s, 404, "Not Found", "File not found", keep);
    };
    if md.is_dir() {
        return text(s, 404, "Not Found", "File not found", keep); // R19b: ZWO sends a broken 200; we do not
    }
    if !protocol::contained(root, &p) {
        return text(s, 403, "Forbidden", "Access forbidden", keep);
    }
    let Ok(mut f) = File::open(&p) else {
        return text(s, 404, "Not Found", "File not found", keep);
    };
    let size = md.len();
    let mtime = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    let tag = protocol::etag(&p, size, mtime);
    let (status, reason, start, len, content_range) = match parse_range(head.header("range"), head.header("if-range"), &tag, size) {
        RangeSpec::Full => (200, "OK", 0, size, None),
        RangeSpec::Partial { start, end } => (206, "Partial Content", start, end - start + 1, Some(format!("bytes {start}-{end}/{size}"))),
        RangeSpec::Unsatisfiable => {
            return write_head(s, 416, "Range Not Satisfiable", &[("Content-Range", format!("bytes */{size}")), ("Content-Length", "0".into())], keep);
        }
    };
    let mut extra = vec![
        ("Content-Type", "application/octet-stream".to_string()),
        ("Accept-Ranges", "bytes".to_string()),
        ("Content-Length", len.to_string()),
        ("ETag", tag),
    ];
    if let Some(cr) = content_range {
        extra.push(("Content-Range", cr));
    }
    write_head(s, status, reason, &extra, keep)?;
    if head.method == "HEAD" {
        return Ok(());
    }
    // R19a: a read that fails or comes up short ends the connection; the client sees a short body
    f.seek(SeekFrom::Start(start))?;
    let mut left = len;
    let mut buf = vec![0u8; CHUNK];
    while left > 0 {
        let n = left.min(CHUNK as u64) as usize;
        throttle(sh, n);
        f.read_exact(&mut buf[..n])?;
        s.write_all(&buf[..n])?;
        left -= n as u64;
    }
    Ok(())
}
