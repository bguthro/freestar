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
        Rig::build(idle_ms, max_conns, rate_reread_ms, (64 << 20, 128 << 20), &|_| {})
    }
    fn build(idle_ms: u64, max_conns: usize, rate_reread_ms: u64, caps: (u64, u64), prepare: &dyn Fn(&Path)) -> Rig {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("fsf-srv-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        let (image, tmp) = (dir.join("image"), dir.join("tmp"));
        std::fs::create_dir_all(image.join("MyWorks")).unwrap();
        std::fs::create_dir_all(tmp.join("zwo")).unwrap();
        std::fs::write(dir.join("secret.txt"), b"TOP SECRET").unwrap();
        prepare(&tmp);
        let cfg = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            image_root: image.clone(),
            tmp_root: tmp.clone(),
            idle: Duration::from_millis(idle_ms),
            max_conns,
            max_requests: 5,
            rate_reread: Duration::from_millis(rate_reread_ms),
            max_upload_file: caps.0,
            max_upload_dir: caps.1,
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
            if slow.set_read_timeout(Some(Duration::from_millis(1))).is_err() {
                break; // the server already closed it (macOS refuses the call on a closed socket)
            }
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

// ---------------------------------------------------------------- uploads (Task 3)

impl Rig {
    fn up(&self) -> PathBuf {
        self.tmp.join("zwo").join("Image")
    }
    fn with_caps(file: u64, dir: u64) -> Rig {
        Rig::build(5000, 16, 20_000, (file, dir), &|_| {})
    }
    fn upload_files(&self) -> Vec<String> {
        let mut v = vec![];
        let mut stack = vec![self.up()];
        while let Some(d) = stack.pop() {
            if let Ok(rd) = std::fs::read_dir(&d) {
                for e in rd.flatten() {
                    if e.path().is_dir() {
                        stack.push(e.path());
                    } else {
                        v.push(e.path().strip_prefix(self.up()).unwrap().display().to_string());
                    }
                }
            }
        }
        v.sort();
        v
    }
}

fn put(s: &mut TcpStream, path: &str, body: &[u8]) -> Resp {
    s.write_all(format!("PUT {path} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes()).unwrap();
    s.write_all(body).unwrap();
    read_resp(s, false)
}

fn multipart(boundary: &str, name: &str, filename: &str, content: &[u8]) -> Vec<u8> {
    let mut b = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
    b.extend_from_slice(content);
    b.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    b
}

fn post(s: &mut TcpStream, content_type: &str, body: &[u8]) -> Resp {
    s.write_all(format!("POST /ai_process HTTP/1.1\r\nHost: x\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes()).unwrap();
    s.write_all(body).unwrap();
    read_resp(s, false)
}

#[test]
fn put_stores_a_file_and_get_returns_it() {
    let rig = Rig::new();
    let d = data(30_000);
    let r = put(&mut rig.conn(), "/ai_process/a.bin", &d);
    assert_eq!((r.status, r.body.len()), (200, 0));
    assert_eq!(r.h("content-type"), Some("text/plain"));
    assert_eq!(std::fs::read(rig.up().join("a.bin")).unwrap(), d);
    let g = get(&mut rig.conn(), "/ai_process/a.bin", "");
    assert_eq!((g.status, g.body), (200, d));
    assert_eq!(rig.upload_files(), vec!["a.bin"]);
}

#[test]
fn put_is_atomic() {
    let rig = Rig::new();
    let mut c = rig.conn();
    c.write_all(b"PUT /ai_process/half.bin HTTP/1.1\r\nHost: x\r\nContent-Length: 100000\r\n\r\n").unwrap();
    c.write_all(&data(50_000)).unwrap();
    drop(c); // the connection is cut half way
    std::thread::sleep(Duration::from_millis(400));
    assert!(rig.upload_files().is_empty(), "{:?}", rig.upload_files());
}

#[test]
fn put_traversal_is_403_and_writes_nothing() {
    let rig = Rig::new();
    let before = snapshot(&rig.dir);
    for p in ["/ai_process/../x", "/ai_process/%2e%2e/x", "/ai_process//../x", "/ai_process/a%5cb", "/ai_process/..%2f..%2fx", "/ai_process/"] {
        let r = put(&mut rig.conn(), p, b"evil");
        assert_eq!((r.status, &r.body[..]), (403, &b"Access forbidden"[..]), "{p}");
    }
    assert_eq!(snapshot(&rig.dir), before);
}

#[test]
fn put_nested_paths_stay_inside_the_upload_dir() {
    let rig = Rig::new();
    assert_eq!(put(&mut rig.conn(), "/ai_process/sub/dir/f.bin", b"nested").status, 200);
    assert_eq!(std::fs::read(rig.up().join("sub/dir/f.bin")).unwrap(), b"nested");
    assert_eq!(get(&mut rig.conn(), "/ai_process/sub/dir/f.bin", "").body, b"nested");
}

#[test]
fn put_caps() {
    let rig = Rig::with_caps(1000, 3000);
    assert_eq!(put(&mut rig.conn(), "/ai_process/big.bin", &data(1001)).status, 413);
    assert!(rig.upload_files().is_empty());
    for i in 0..3 {
        assert_eq!(put(&mut rig.conn(), &format!("/ai_process/f{i}.bin"), &data(900)).status, 200, "{i}");
    }
    let r = put(&mut rig.conn(), "/ai_process/f3.bin", &data(900));
    assert_eq!(r.status, 413, "the directory total would pass 3000");
    assert_eq!(rig.upload_files(), vec!["f0.bin", "f1.bin", "f2.bin"], "no partial file and no temporary left");
    // a body longer than it declared is cut at the declared length
    let mut c = rig.conn();
    c.write_all(b"PUT /ai_process/cut.bin HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\nConnection: close\r\n\r\n0123456789ABCDEFGHIJ").unwrap();
    let _ = read_head(&mut c);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(std::fs::read(rig.up().join("cut.bin")).unwrap_or_default(), b"0123456789");
}

/// Final review: a slow upload that began before another one committed must still see that file
/// when it checks the directory cap (the size was sampled once, at the start).
#[test]
fn put_cap_sees_files_committed_while_an_upload_is_in_flight() {
    let rig = Rig::with_caps(1000, 1500);
    let mut slow = rig.conn();
    slow.write_all(b"PUT /ai_process/slow.bin HTTP/1.1\r\nHost: x\r\nContent-Length: 800\r\n\r\n").unwrap();
    slow.write_all(&data(100)).unwrap();
    std::thread::sleep(Duration::from_millis(300)); // it has started and sampled an empty directory
    assert_eq!(put(&mut rig.conn(), "/ai_process/fast.bin", &data(900)).status, 200);
    slow.write_all(&data(700)).unwrap();
    // 900 committed + 800 would be 1700 > 1500
    assert_eq!(read_resp(&mut slow, false).status, 413);
    assert_eq!(rig.upload_files(), vec!["fast.bin"], "the refused upload leaves nothing");
}

#[test]
fn framing_is_strict() {
    let rig = Rig::new();
    let status = |raw: &str| {
        let mut c = rig.conn();
        c.write_all(raw.as_bytes()).unwrap();
        read_head(&mut c).map(|(s, _)| s)
    };
    assert_eq!(status("PUT /ai_process/a HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nabcd\r\n0\r\n\r\n"), Some(501));
    assert_eq!(status("PUT /ai_process/a HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nContent-Length: 4\r\n\r\nabcd"), Some(400));
    assert_eq!(status("PUT /ai_process/a HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nContent-Length: 5\r\n\r\nabcd"), Some(400));
    assert_eq!(status("PUT /ai_process/a HTTP/1.1\r\nHost: x\r\nContent-Length: 99999999999999999999999\r\n\r\n"), Some(400));
    assert_eq!(status("PUT /ai_process/a HTTP/1.1\r\nHost: x\r\n\r\n"), Some(411));
    assert_eq!(status("PUT /ai_process/a HTTP/1.1\r\nHost: x\r\nContent-Length: -1\r\n\r\n"), Some(400));
    assert!(rig.upload_files().is_empty());
    // Expect: 100-continue is answered before the body is read
    let mut c = rig.conn();
    c.write_all(b"PUT /ai_process/e.bin HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nExpect: 100-continue\r\n\r\n").unwrap();
    assert_eq!(read_head(&mut c).unwrap().0, 100);
    c.write_all(b"abcd").unwrap();
    assert_eq!(read_resp(&mut c, false).status, 200);
    assert_eq!(std::fs::read(rig.up().join("e.bin")).unwrap(), b"abcd");
    // ... and an upload that will be refused never gets a 100
    let small = Rig::with_caps(10, 100);
    let mut c = small.conn();
    c.write_all(b"PUT /ai_process/e.bin HTTP/1.1\r\nHost: x\r\nContent-Length: 50\r\nExpect: 100-continue\r\n\r\n").unwrap();
    assert_eq!(read_head(&mut c).unwrap().0, 413);
}

#[test]
fn post_multipart_stores_the_file_part() {
    let rig = Rig::with_caps(1000, 100_000);
    let ct = "multipart/form-data; boundary=BB";
    let r = post(&mut rig.conn(), ct, &multipart("BB", "file", "shot.jpg", b"JPEGDATA"));
    assert_eq!(r.status, 200);
    assert_eq!(std::fs::read(rig.up().join("shot.jpg")).unwrap(), b"JPEGDATA");
    let r = post(&mut rig.conn(), ct, &multipart("BB", "other", "x.jpg", b"D"));
    assert_eq!((r.status, &r.body[..]), (400, &b"No file uploaded"[..]));
    assert_eq!(post(&mut rig.conn(), "text/plain", b"hello").status, 400);
    assert_eq!(post(&mut rig.conn(), "multipart/form-data; boundary=BB", b"not multipart at all").status, 400);
    let r = post(&mut rig.conn(), ct, &multipart("BB", "file", "a/b.jpg", b"D"));
    assert_eq!((r.status, &r.body[..]), (403, &b"Access forbidden"[..]));
    assert_eq!(post(&mut rig.conn(), ct, &multipart("BB", "file", "big.jpg", &data(2000))).status, 413);
    assert_eq!(rig.upload_files(), vec!["shot.jpg"], "refusals leave nothing behind, not even a temporary");
}

#[test]
fn concurrent_uploads_of_the_same_name_leave_one_complete_file() {
    let rig = Rig::new();
    let addr = rig.h.as_ref().unwrap().addr;
    let threads: Vec<_> = (0..8u8)
        .map(|i| {
            std::thread::spawn(move || {
                let mut c = TcpStream::connect(addr).unwrap();
                c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
                put(&mut c, "/ai_process/same.bin", &vec![i + 1; 200_000]).status
            })
        })
        .collect();
    for t in threads {
        assert_eq!(t.join().unwrap(), 200);
    }
    let got = std::fs::read(rig.up().join("same.bin")).unwrap();
    assert_eq!(got.len(), 200_000);
    assert!(got.iter().all(|b| *b == got[0]), "a mixture of two uploads");
    assert_eq!(rig.upload_files(), vec!["same.bin"], "no temporary left");
}

#[test]
fn upload_txt_resolution() {
    let rig = Rig::new();
    let get_txt = |rig: &Rig| get(&mut rig.conn(), "/ai_process/upload.txt", "");
    assert_eq!(get_txt(&rig).status, 404);
    std::fs::create_dir_all(rig.image.join("ai_process")).unwrap();
    std::fs::write(rig.image.join("ai_process/upload.txt"), b"FROM IMAGE STORE").unwrap();
    assert_eq!(get_txt(&rig).body, b"FROM IMAGE STORE");
    std::fs::create_dir_all(rig.up()).unwrap();
    std::fs::write(rig.up().join("upload.txt"), b"FROM TMP").unwrap();
    assert_eq!(get_txt(&rig).body, b"FROM TMP", "the upload directory wins");
    std::fs::remove_file(rig.up().join("upload.txt")).unwrap();
    std::fs::remove_file(rig.image.join("ai_process/upload.txt")).unwrap();
    let r = get_txt(&rig);
    assert_eq!((r.status, &r.body[..]), (404, &b"File not found"[..]));
}

#[test]
fn startup_clears_only_stale_temporaries() {
    let rig = Rig::build(5000, 16, 20_000, (64 << 20, 128 << 20), &|tmp| {
        let up = tmp.join("zwo/Image");
        std::fs::create_dir_all(up.join("keepdir")).unwrap();
        std::fs::write(up.join(".upload-1-1"), b"stale").unwrap();
        std::fs::write(up.join("keep.bin"), b"keep").unwrap();
        std::fs::create_dir_all(up.join(".upload-dir")).unwrap();
    });
    assert_eq!(rig.upload_files(), vec!["keep.bin"]);
    assert!(rig.up().join("keepdir").is_dir() && rig.up().join(".upload-dir").is_dir());
}

#[test]
fn uploads_never_touch_the_image_root() {
    let rig = Rig::new();
    rig.file("MyWorks/pic.jpg", &data(100));
    let before = snapshot(&rig.image);
    put(&mut rig.conn(), "/ai_process/x.bin", b"1");
    post(&mut rig.conn(), "multipart/form-data; boundary=BB", &multipart("BB", "file", "y.bin", b"2"));
    put(&mut rig.conn(), "/MyWorks/evil.bin", b"3");
    assert_eq!(snapshot(&rig.image), before);
}
