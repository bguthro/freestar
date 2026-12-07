// SPDX-License-Identifier: GPL-3.0-or-later
//! Loopback tests of the HTTP server: every status and header of design section 5.
use freestar_fileserver::protocol::etag;
use freestar_fileserver::server::{serve, Config, Handle};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Rig {
    h: Option<Handle>,
    dir: PathBuf,
    image: PathBuf,
    tmp: PathBuf,
}

impl Rig {
    fn new() -> Rig {
        Rig::with(5000, 16, 20_000)
    }
    fn with(idle_ms: u64, max_conns: usize, rate_reread_ms: u64) -> Rig {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("fsf-srv-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        let (image, tmp) = (dir.join("image"), dir.join("tmp"));
        std::fs::create_dir_all(image.join("MyWorks")).unwrap();
        std::fs::create_dir_all(tmp.join("zwo")).unwrap();
        std::fs::write(dir.join("secret.txt"), b"TOP SECRET").unwrap();
        let cfg = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            image_root: image.clone(),
            tmp_root: tmp.clone(),
            idle: Duration::from_millis(idle_ms),
            max_conns,
            max_requests: 5,
            rate_reread: Duration::from_millis(rate_reread_ms),
        };
        let h = serve(cfg).unwrap();
        Rig { h: Some(h), dir, image, tmp }
    }
    fn conn(&self) -> TcpStream {
        let s = TcpStream::connect(self.h.as_ref().unwrap().addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s
    }
    fn file(&self, rel: &str, data: &[u8]) -> PathBuf {
        let p = self.image.join(rel);
        std::fs::write(&p, data).unwrap();
        p
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(h) = self.h.take() {
            h.stop();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug)]
struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Resp {
    fn h(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

fn read_head(s: &mut TcpStream) -> Option<(u16, Vec<(String, String)>)> {
    let mut buf = Vec::new();
    let mut b = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        match s.read(&mut b) {
            Ok(1) => buf.push(b[0]),
            _ => return None,
        }
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    let mut lines = text.split("\r\n");
    let status: u16 = lines.next()?.split(' ').nth(1)?.parse().ok()?;
    let headers = lines.filter(|l| !l.is_empty()).filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
    Some((status, headers))
}

fn read_resp(s: &mut TcpStream, head_only: bool) -> Resp {
    let (status, headers) = read_head(s).expect("a response head");
    let mut r = Resp { status, headers, body: vec![] };
    if !head_only {
        let n: usize = r.h("content-length").map_or(0, |v| v.parse().unwrap());
        r.body = vec![0; n];
        s.read_exact(&mut r.body).unwrap();
    }
    r
}

fn get(s: &mut TcpStream, path: &str, extra: &str) -> Resp {
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n{extra}\r\n").as_bytes()).unwrap();
    read_resp(s, false)
}

fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 251) as u8).collect()
}

fn mtime(p: &Path) -> u64 {
    std::fs::metadata(p).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

#[test]
fn a_file_is_served_with_the_pinned_headers() {
    let rig = Rig::new();
    let d = data(5000);
    let p = rig.file("MyWorks/pic.jpg", &d);
    let r = get(&mut rig.conn(), "/MyWorks/pic.jpg", "");
    assert_eq!(r.status, 200);
    assert_eq!(r.h("content-type"), Some("application/octet-stream"));
    assert_eq!(r.h("accept-ranges"), Some("bytes"));
    assert_eq!(r.h("content-length"), Some("5000"));
    let want = etag(&p, 5000, mtime(&p));
    assert_eq!(r.h("etag"), Some(want.as_str()));
    assert!(!r.h("etag").unwrap().contains('"'), "the ETag is unquoted");
    assert_eq!(r.body, d);
}

#[test]
fn head_is_get_without_a_body() {
    let rig = Rig::new();
    let d = data(3000);
    rig.file("MyWorks/pic.jpg", &d);
    let mut c = rig.conn();
    c.write_all(b"HEAD /MyWorks/pic.jpg HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let r = read_resp(&mut c, true);
    assert_eq!(r.status, 200);
    assert_eq!(r.h("content-length"), Some("3000"));
    assert_eq!(r.h("accept-ranges"), Some("bytes"));
    // the stream is still in step: a GET on the same connection gets the whole body
    let g = get(&mut c, "/MyWorks/pic.jpg", "");
    assert_eq!(g.body, d);
}

#[test]
fn a_missing_file_is_404_with_the_text() {
    let rig = Rig::new();
    let r = get(&mut rig.conn(), "/MyWorks/nope.jpg", "");
    assert_eq!(r.status, 404);
    assert_eq!(r.h("content-type"), Some("text/plain"));
    assert_eq!(r.body, b"File not found");
}

#[test]
fn traversal_is_refused() {
    let rig = Rig::new();
    std::os::unix::fs::symlink(&rig.dir, rig.image.join("link")).unwrap();
    for p in ["/../secret.txt", "/%2e%2e/secret.txt", "/a/../../secret.txt", "/..%2fsecret.txt", "/%2E%2E%2Fsecret.txt",
              "//..//secret.txt", "/a%5c..%5csecret.txt", "/a\\..\\secret.txt", "/MyWorks/%00/../../secret.txt", "/link/secret.txt"] {
        let r = get(&mut rig.conn(), p, "");
        assert_eq!(r.status, 403, "{p}");
        assert_eq!(r.body, b"Access forbidden", "{p}");
        assert_eq!(r.h("content-type"), Some("text/plain"));
    }
    // a double-encoded dot is just a name that does not exist
    assert_eq!(get(&mut rig.conn(), "/%252e%252e/secret.txt", "").status, 404);
}

#[test]
fn a_directory_is_404() {
    let rig = Rig::new();
    for p in ["/", "/MyWorks", "/MyWorks/"] {
        let r = get(&mut rig.conn(), p, "");
        assert_eq!((r.status, &r.body[..]), (404, &b"File not found"[..]), "{p}");
    }
}

#[test]
fn ranges_over_the_wire() {
    let rig = Rig::new();
    let d = data(1000);
    rig.file("MyWorks/pic.jpg", &d);
    let u = "/MyWorks/pic.jpg";
    let r = get(&mut rig.conn(), u, "Range: bytes=2-5\r\n");
    assert_eq!(r.status, 206);
    assert_eq!(r.h("content-range"), Some("bytes 2-5/1000"));
    assert_eq!(r.h("content-length"), Some("4"));
    assert_eq!(r.body, &d[2..6]);
    let r = get(&mut rig.conn(), u, "Range: bytes=-3\r\n");
    assert_eq!((r.status, r.body), (206, d[997..].to_vec()));
    let r = get(&mut rig.conn(), u, "Range: bytes=2000-\r\n");
    assert_eq!(r.status, 416);
    assert_eq!(r.h("content-range"), Some("bytes */1000"));
    let r = get(&mut rig.conn(), u, "Range: bytes=0-1,5-6\r\n");
    assert_eq!((r.status, r.body.len()), (200, 1000));
    let tag = get(&mut rig.conn(), u, "").h("etag").unwrap().to_string();
    let r = get(&mut rig.conn(), u, "Range: bytes=0-9\r\nIf-Range: something-else\r\n");
    assert_eq!((r.status, r.body.len()), (200, 1000));
    let r = get(&mut rig.conn(), u, &format!("Range: bytes=0-9\r\nIf-Range: {tag}\r\n"));
    assert_eq!((r.status, r.body.len()), (206, 10));
}

#[test]
fn keepalive_allows_five_requests_then_closes() {
    let rig = Rig::new();
    rig.file("MyWorks/pic.jpg", &data(100));
    let mut c = rig.conn();
    for i in 1..=5 {
        let r = get(&mut c, "/MyWorks/pic.jpg", "");
        assert_eq!(r.status, 200);
        let close = r.h("connection").is_some_and(|v| v.eq_ignore_ascii_case("close"));
        assert_eq!(close, i == 5, "request {i}");
    }
    let mut b = [0u8; 1];
    assert_eq!(c.read(&mut b).unwrap_or(0), 0, "closed after the fifth");
}

#[test]
fn an_idle_connection_is_closed() {
    let rig = Rig::with(300, 16, 20_000);
    let mut c = rig.conn();
    let t = Instant::now();
    let mut b = [0u8; 1];
    assert_eq!(c.read(&mut b).unwrap_or(0), 0);
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
}

#[test]
fn a_head_dribbled_one_byte_at_a_time_is_dropped_and_others_are_served() {
    let rig = Rig::with(300, 16, 20_000);
    rig.file("MyWorks/pic.jpg", &data(100));
    let mut slow = rig.conn();
    slow.write_all(b"GET /MyWorks/pic.jpg HTTP/1.1\r\nHost: x\r\nX-Slow: ").unwrap();
    let t = Instant::now();
    let dropped = std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(100));
            if slow.write_all(b"a").is_err() || t.elapsed() > Duration::from_secs(5) {
                break;
            }
            slow.set_read_timeout(Some(Duration::from_millis(1))).unwrap();
            let mut b = [0u8; 1];
            if let Ok(0) = slow.read(&mut b) {
                break;
            }
        }
        t.elapsed()
    });
    let started = Instant::now();
    assert_eq!(get(&mut rig.conn(), "/MyWorks/pic.jpg", "").status, 200);
    assert!(started.elapsed() < Duration::from_millis(500));
    assert!(dropped.join().unwrap() < Duration::from_secs(3), "the dribbling client was not dropped");
}

#[test]
fn an_oversized_head_is_431_and_a_malformed_one_400() {
    let rig = Rig::new();
    let mut c = rig.conn();
    let r = get(&mut c, "/x", &format!("X-Big: {}\r\n", "a".repeat(9000)));
    assert_eq!(r.status, 431);
    let many: String = (0..40).map(|i| format!("X-{i}: v\r\n")).collect();
    assert_eq!(get(&mut rig.conn(), "/x", &many).status, 431);
    let mut c = rig.conn();
    c.write_all(b"GARBAGE\r\n\r\n").unwrap();
    assert_eq!(read_resp(&mut c, false).status, 400);
}

#[test]
fn at_most_the_connection_limit_are_served_at_once() {
    let rig = Rig::with(3000, 2, 20_000);
    rig.file("MyWorks/pic.jpg", &data(10));
    let mut c1 = rig.conn();
    let mut c2 = rig.conn();
    assert_eq!(get(&mut c1, "/MyWorks/pic.jpg", "").status, 200);
    assert_eq!(get(&mut c2, "/MyWorks/pic.jpg", "").status, 200);
    let mut c3 = rig.conn();
    c3.write_all(b"GET /MyWorks/pic.jpg HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    c3.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let mut b = [0u8; 1];
    assert!(c3.read(&mut b).is_err(), "a third connection must wait while two are in use");
    drop(c1);
    c3.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert_eq!(read_resp(&mut c3, false).status, 200);
}

#[test]
fn a_client_that_stops_reading_frees_its_slot() {
    let rig = Rig::with(300, 1, 20_000);
    let p = rig.file("MyWorks/big.bin", &[]);
    std::fs::File::options().write(true).open(&p).unwrap().set_len(256 << 20).unwrap();
    rig.file("MyWorks/pic.jpg", &data(10));
    let mut stuck = rig.conn();
    stuck.write_all(b"GET /MyWorks/big.bin HTTP/1.1\r\nHost: x\r\n\r\n").unwrap(); // and never read
    std::thread::sleep(Duration::from_millis(200));
    let mut c = rig.conn();
    c.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    assert_eq!(get(&mut c, "/MyWorks/pic.jpg", "").status, 200);
    drop(stuck);
}

#[test]
fn the_rate_limit_file_is_obeyed() {
    let rig = Rig::with(5000, 16, 200);
    rig.file("MyWorks/pic.jpg", &data(200 * 1024));
    let rate = rig.tmp.join("zwo/http_download_rate_limit");
    let timed = |rig: &Rig| {
        let t = Instant::now();
        assert_eq!(get(&mut rig.conn(), "/MyWorks/pic.jpg", "").status, 200);
        t.elapsed()
    };
    std::fs::write(&rate, "65536\n").unwrap();
    assert!(timed(&rig) >= Duration::from_secs(2), "65536 B/s must slow a 200 KiB download");
    std::fs::remove_file(&rate).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert!(timed(&rig) < Duration::from_secs(1), "no file, no limit");
    std::fs::write(&rate, "99999999999").unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let t = timed(&rig);
    assert!(t < Duration::from_millis(1500), "an invalid value uses 1 MiB/s, not 64 KiB/s: {t:?}");
}

#[test]
fn a_short_read_closes_the_connection() {
    let rig = Rig::with(3000, 16, 20_000);
    let p = rig.file("MyWorks/big.bin", &[]);
    let f = std::fs::File::options().write(true).open(&p).unwrap();
    f.set_len(128 << 20).unwrap();
    let mut c = rig.conn();
    c.write_all(b"GET /MyWorks/big.bin HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let (status, headers) = read_head(&mut c).unwrap();
    assert_eq!(status, 200);
    let want: usize = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).unwrap().1.parse().unwrap();
    f.set_len(1 << 20).unwrap(); // the file shrinks mid-download
    let mut got = 0usize;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        match c.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => got += n,
        }
    }
    assert!(got < want, "got {got} of {want}: the server must close rather than pad or hang");
}

fn snapshot(root: &Path) -> Vec<(String, u64, u64)> {
    let mut v = vec![];
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let md = e.metadata().unwrap();
            v.push((e.path().display().to_string(), md.len(), mtime(&e.path())));
            if md.is_dir() {
                stack.push(e.path());
            }
        }
    }
    v.sort();
    v
}

#[test]
fn nothing_is_written_to_the_image_root() {
    let rig = Rig::new();
    rig.file("MyWorks/pic.jpg", &data(4000));
    let before = snapshot(&rig.image);
    let mut c = rig.conn();
    get(&mut c, "/MyWorks/pic.jpg", "");
    get(&mut c, "/MyWorks/pic.jpg", "Range: bytes=1-2\r\n");
    get(&mut c, "/../secret.txt", "");
    get(&mut c, "/MyWorks", "");
    get(&mut rig.conn(), "/nope", "");
    c = rig.conn();
    c.write_all(b"PUT /MyWorks/evil HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\nabcd").unwrap();
    let _ = read_head(&mut c);
    assert_eq!(snapshot(&rig.image), before);
}
