// SPDX-License-Identifier: GPL-3.0-or-later
//! The HTTP server: accept loop, connection pool, keep-alive, the routes. Request heads are
//! parsed by `httparse`; everything else is ours. Rule numbers are seestar-spec's
//! `spec/media/files-and-album.md`.
use crate::protocol::{self, multipart_boundary, parse_range, parse_rate_limit, read_file_part, Bucket, MultipartError, RangeSpec, CHUNK, MAX_HEAD, MAX_HEADERS};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
    /// Upload caps (design 5.4): bytes per file and bytes in the whole upload directory.
    pub max_upload_file: u64,
    pub max_upload_dir: u64,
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
    /// Bytes written so far by uploads still in progress. The directory-size check and a
    /// finished upload's rename both happen under this lock, so a size is never counted twice
    /// or missed.
    inflight: Mutex<u64>,
    /// Bytes uploads have committed since the server started (changed under the `inflight` lock): what a walk made earlier has not counted.
    landed: AtomicU64,
    seq: AtomicU64,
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
    clear_stale_temporaries(&cfg.upload_dir());
    let sh = Arc::new(Shared {
        cfg,
        slots: (Mutex::new(0), Condvar::new()),
        rate: Mutex::new(RateState::default()),
        inflight: Mutex::new(0),
        landed: AtomicU64::new(0),
        seq: AtomicU64::new(0),
    });
    let st = stop.clone();
    let join = thread::spawn(move || accept_loop(listener, sh, st));
    Ok(Handle { addr, stop, join: Some(join) })
}

const TEMP_PREFIX: &str = ".upload-";

/// A crash or power cut can leave half-written uploads behind; they are never complete files.
fn clear_stale_temporaries(up: &Path) {
    if let Ok(rd) = std::fs::read_dir(up) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(TEMP_PREFIX) && e.file_type().is_ok_and(|t| t.is_file()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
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
    // a peer that sends a byte every 90 ms never times out a read: the whole drain is limited too (review R25)
    let end = Instant::now() + Duration::from_secs(2);
    while total < (1 << 20) && Instant::now() < end {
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
        match respond(&mut s, sh, &head, &mut buf, keep) {
            Ok(true) => {}
            _ => return,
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

const AI_PROCESS: &str = "/ai_process";

/// Handle one request; true if the connection may carry another.
fn respond(s: &mut TcpStream, sh: &Shared, head: &Head, buf: &mut Vec<u8>, keep: bool) -> io::Result<bool> {
    let path = head.path.as_str();
    match head.method.as_str() {
        "GET" | "HEAD" => download(s, sh, head, keep),
        "PUT" if path.starts_with("/ai_process/") => put(s, sh, head, buf, keep),
        "POST" if path == AI_PROCESS || path == "/ai_process/" => post(s, sh, head, buf),
        _ if head.has_body() => refuse(s, 404, "Not Found", "File not found"),
        _ => text(s, 404, "Not Found", "File not found", keep).map(|_| keep),
    }
}

/// An error reply to a request whose body we are not going to read: send it, then close
/// without a reset.
fn refuse(s: &mut TcpStream, status: u16, reason: &str, body: &str) -> io::Result<bool> {
    text(s, status, reason, body, false)?;
    lingering_close(s);
    Ok(false)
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

enum Located {
    File(PathBuf, std::fs::Metadata),
    Forbidden,
    Missing,
}

fn locate(root: &Path, url_path: &str) -> Located {
    let Ok(p) = protocol::resolve(root, url_path) else { return Located::Forbidden };
    let Ok(md) = std::fs::metadata(&p) else { return Located::Missing };
    if md.is_dir() {
        return Located::Missing; // R19b: ZWO sends a broken 200 for a directory; we do not
    }
    if !protocol::contained(root, &p) {
        return Located::Forbidden;
    }
    Located::File(p, md)
}

/// R19a: `GET /(.*)` under the image root. `/ai_process/(.*)` is first looked up in the upload
/// directory (the 9.75 static mount) and, if it is not there, in the image store like any path.
fn download(s: &mut TcpStream, sh: &Shared, head: &Head, keep: bool) -> io::Result<bool> {
    if let Some(rest) = head.path.strip_prefix("/ai_process/") {
        match locate(&sh.cfg.upload_dir(), rest) {
            Located::File(p, md) => return send_file(s, sh, head, &p, &md, keep),
            Located::Forbidden => return text(s, 403, "Forbidden", "Access forbidden", keep).map(|_| keep),
            Located::Missing => {}
        }
    }
    match locate(&sh.cfg.image_root, &head.path) {
        Located::File(p, md) => send_file(s, sh, head, &p, &md, keep),
        Located::Forbidden => text(s, 403, "Forbidden", "Access forbidden", keep).map(|_| keep),
        Located::Missing => text(s, 404, "Not Found", "File not found", keep).map(|_| keep),
    }
}

fn send_file(s: &mut TcpStream, sh: &Shared, head: &Head, p: &Path, md: &std::fs::Metadata, keep: bool) -> io::Result<bool> {
    let Ok(mut f) = File::open(p) else {
        return text(s, 404, "Not Found", "File not found", keep).map(|_| keep);
    };
    let size = md.len();
    let mtime = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    let tag = protocol::etag(p, size, mtime);
    let (status, reason, start, len, content_range) = match parse_range(head.header("range"), head.header("if-range"), &tag, size) {
        RangeSpec::Full => (200, "OK", 0, size, None),
        RangeSpec::Partial { start, end } => (206, "Partial Content", start, end - start + 1, Some(format!("bytes {start}-{end}/{size}"))),
        RangeSpec::Unsatisfiable => {
            write_head(s, 416, "Range Not Satisfiable", &[("Content-Range", format!("bytes */{size}")), ("Content-Length", "0".into())], keep)?;
            return Ok(keep);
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
        return Ok(keep);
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
    Ok(keep)
}

// ------------------------------------------------------------------ uploads (design 5.4, 5.5)

type Refusal = (u16, &'static str, &'static str);

/// The body length of an upload request, or why it is refused. Strict: a request that could be
/// framed two ways is never accepted.
fn framing(head: &Head) -> Result<u64, Refusal> {
    let lens: Vec<&str> = head.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim()).collect();
    let te = head.header("transfer-encoding").is_some();
    if te && !lens.is_empty() {
        return Err((400, "Bad Request", "Bad request"));
    }
    if te {
        return Err((501, "Not Implemented", "Not implemented"));
    }
    let Some(first) = lens.first() else { return Err((411, "Length Required", "Length required")) };
    if lens.iter().any(|l| l != first) || first.is_empty() || !first.bytes().all(|b| b.is_ascii_digit()) {
        return Err((400, "Bad Request", "Bad request"));
    }
    first.parse().map_err(|_| (400, "Bad Request", "Bad request"))
}

fn expect_continue(s: &mut TcpStream, head: &Head) -> io::Result<()> {
    if head.header("expect").is_some_and(|v| v.eq_ignore_ascii_case("100-continue")) {
        s.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    Ok(())
}

/// The request body: what was read past the head, then the socket, never more than `left`.
struct Body<'a> {
    buf: &'a mut Vec<u8>,
    s: &'a mut TcpStream,
    left: u64,
}

impl Read for Body<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 || out.is_empty() {
            return Ok(0);
        }
        let want = out.len().min(self.left.min(usize::MAX as u64) as usize);
        let n = if self.buf.is_empty() {
            self.s.read(&mut out[..want])?
        } else {
            let k = want.min(self.buf.len());
            out[..k].copy_from_slice(&self.buf[..k]);
            self.buf.drain(..k);
            k
        };
        self.left -= n as u64;
        Ok(n)
    }
}

/// An upload in progress: a hidden temporary file that is removed unless it is committed.
struct Temp<'a> {
    sh: &'a Shared,
    path: PathBuf,
    file: File,
    wrote: u64,
    /// The upload directory as last measured, what this upload had written then, and `landed` then.
    measured: Option<(u64, u64, u64)>,
    over: bool,
    done: bool,
}

/// How much one upload writes between measurements of the upload directory.
const MEASURE_EVERY: u64 = 1 << 20;

fn dir_total(d: &Path) -> u64 {
    let mut total = 0;
    if let Ok(rd) = std::fs::read_dir(d) {
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                total += dir_total(&e.path());
            } else if t.is_file() && !e.file_name().to_string_lossy().starts_with(TEMP_PREFIX) {
                total += e.metadata().map_or(0, |m| m.len());
            }
        }
    }
    total
}

impl<'a> Temp<'a> {
    fn new(sh: &'a Shared) -> io::Result<Temp<'a>> {
        let up = sh.cfg.upload_dir();
        std::fs::create_dir_all(&up)?;
        let path = up.join(format!("{TEMP_PREFIX}{}-{}", std::process::id(), sh.seq.fetch_add(1, Ordering::SeqCst)));
        let file = File::options().write(true).create_new(true).open(&path)?;
        Ok(Temp { sh, path, file, wrote: 0, measured: None, over: false, done: false })
    }

    /// Move the finished upload to `target`; the size accounting changes in the same step.
    fn commit(mut self, target: &Path) -> io::Result<()> {
        let mut g = self.sh.inflight.lock().unwrap();
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
            if !protocol::contained(&self.sh.cfg.upload_dir(), parent) {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
        }
        std::fs::rename(&self.path, target)?;
        *g -= self.wrote;
        self.sh.landed.fetch_add(self.wrote, Ordering::SeqCst);
        self.done = true;
        Ok(())
    }
}

impl Write for Temp<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        {
            let mut g = self.sh.inflight.lock().unwrap();
            // The directory is measured now, under the lock commits also hold: a file another
            // upload committed since this one began is counted (temporaries never are; `inflight` has them).
            // the walk is made when the upload starts and every MEASURE_EVERY bytes after, not on every write (a 64 MiB upload in 8 KiB writes
            // was 8,000 walks); what other uploads commit in between is added from `landed`. A refusal is checked against a fresh walk,
            // since files may have been deleted (shortcut: a deletion is seen only then).
            let landed = self.sh.landed.load(Ordering::SeqCst);
            let (base, at, landed_at) = match self.measured {
                Some(m) if self.wrote - m.1 < MEASURE_EVERY => m,
                _ => (dir_total(&self.sh.cfg.upload_dir()), self.wrote, landed),
            };
            self.measured = Some((base, at, landed_at));
            if base + (landed - landed_at) + *g + data.len() as u64 > self.sh.cfg.max_upload_dir {
                let fresh = dir_total(&self.sh.cfg.upload_dir());
                self.measured = Some((fresh, self.wrote, landed));
                if fresh + *g + data.len() as u64 > self.sh.cfg.max_upload_dir {
                    self.over = true;
                    return Err(io::Error::other("the upload directory is full"));
                }
            }
            *g += data.len() as u64;
        }
        self.wrote += data.len() as u64;
        self.file.write_all(data)?;
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Drop for Temp<'_> {
    fn drop(&mut self) {
        if !self.done {
            *self.sh.inflight.lock().unwrap() -= self.wrote;
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// `PUT /ai_process/(.*)`: stream the body to a file under the upload directory.
fn put(s: &mut TcpStream, sh: &Shared, head: &Head, buf: &mut Vec<u8>, keep: bool) -> io::Result<bool> {
    let len = match framing(head) {
        Ok(l) => l,
        Err((c, r, b)) => return refuse(s, c, r, b),
    };
    let up = sh.cfg.upload_dir();
    let rest = head.path.strip_prefix("/ai_process/").unwrap_or("");
    let target = match protocol::resolve(&up, rest) {
        Ok(t) if t != up => t,
        _ => return refuse(s, 403, "Forbidden", "Access forbidden"),
    };
    if len > sh.cfg.max_upload_file {
        return refuse(s, 413, "Payload Too Large", "Payload too large");
    }
    let Ok(mut temp) = Temp::new(sh) else { return refuse(s, 500, "Internal Server Error", "Cannot store the file") };
    expect_continue(s, head)?;
    let _ = s.set_read_timeout(Some(sh.cfg.idle));
    let copied = io::copy(&mut Body { buf, s, left: len }, &mut temp);
    match copied {
        Ok(n) if n == len => {}
        _ => {
            // the temporary file goes before any reply, so a client that looks right away sees nothing left
            let over = temp.over;
            drop(temp);
            // otherwise the client went away or stalled: nothing is kept, nobody to tell
            return if over { refuse(s, 413, "Payload Too Large", "Payload too large") } else { Ok(false) };
        }
    }
    match temp.commit(&target) {
        Ok(()) => text(s, 200, "OK", "", keep).map(|_| keep),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => refuse(s, 403, "Forbidden", "Access forbidden"),
        Err(_) => refuse(s, 500, "Internal Server Error", "Cannot store the file"),
    }
}

/// `POST /ai_process`: a multipart form with one file field.
fn post(s: &mut TcpStream, sh: &Shared, head: &Head, buf: &mut Vec<u8>) -> io::Result<bool> {
    let len = match framing(head) {
        Ok(l) => l,
        Err((c, r, b)) => return refuse(s, c, r, b),
    };
    let Some(boundary) = head.header("content-type").and_then(multipart_boundary) else {
        return refuse(s, 400, "Bad Request", "Bad request");
    };
    if len > sh.cfg.max_upload_file + 65536 {
        return refuse(s, 413, "Payload Too Large", "Payload too large");
    }
    let Ok(mut temp) = Temp::new(sh) else { return refuse(s, 500, "Internal Server Error", "Cannot store the file") };
    expect_continue(s, head)?;
    let _ = s.set_read_timeout(Some(sh.cfg.idle));
    let part = read_file_part(Body { buf, s, left: len }, &boundary, sh.cfg.max_upload_file, &mut temp);
    match part {
        Ok(p) => {
            let up = sh.cfg.upload_dir();
            match protocol::resolve(&up, &p.filename) {
                Ok(target) if target != up => match temp.commit(&target) {
                    // the rest of the body is unread, so the connection is not reused
                    Ok(()) => refuse(s, 200, "OK", ""),
                    Err(_) => refuse(s, 500, "Internal Server Error", "Cannot store the file"),
                },
                _ => refuse(s, 403, "Forbidden", "Access forbidden"),
            }
        }
        Err(e) => {
            let over = temp.over;
            drop(temp); // before the reply, as in `put`
            match e {
                _ if over => refuse(s, 413, "Payload Too Large", "Payload too large"),
                MultipartError::NoFile => refuse(s, 400, "Bad Request", "No file uploaded"),
                MultipartError::BadName => refuse(s, 403, "Forbidden", "Access forbidden"),
                MultipartError::TooLarge => refuse(s, 413, "Payload Too Large", "Payload too large"),
                MultipartError::Malformed => refuse(s, 400, "Bad Request", "Bad request"),
                MultipartError::Io => Ok(false),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_peer_that_drips_bytes_cannot_hold_the_connection_open_past_the_linger_limit() {
        // review R25: each read had its own 100 ms limit and only the 1 MiB total ended the loop, so one byte every 90 ms held a slot for a day
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let peer = std::thread::spawn(move || {
            let mut c = TcpStream::connect(addr).unwrap();
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(6) {
                if c.write_all(b"x").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let (mut s, _) = listener.accept().unwrap();
        let t = Instant::now();
        lingering_close(&mut s);
        assert!(t.elapsed() < Duration::from_secs(3), "the linger ran {:?}", t.elapsed());
        drop(s);
        let _ = peer.join();
    }
}
