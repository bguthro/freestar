// SPDX-License-Identifier: GPL-3.0-or-later
//! A deterministic fuzz pass: random and mutated request heads against a live server, and random
//! and mutated multipart bodies against the reader. No panic, no hang, and the server still works.
use freestar_fileserver::protocol::{multipart_boundary, parse_range, read_file_part, resolve};
use freestar_fileserver::server::{serve, Config};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut v = seed.to_vec();
    for _ in 0..rng.below(6) {
        match rng.below(5) {
            0 if !v.is_empty() => {
                let i = rng.below(v.len());
                v[i] = rng.next() as u8;
            }
            1 if !v.is_empty() => {
                let i = rng.below(v.len());
                v.truncate(i);
            }
            2 => {
                let i = rng.below(v.len() + 1);
                v.insert(i, rng.next() as u8);
            }
            3 if !v.is_empty() => {
                let (a, b) = (rng.below(v.len()), rng.below(v.len()));
                let chunk = v[a.min(b)..a.max(b)].to_vec();
                let at = rng.below(v.len() + 1);
                for (k, byte) in chunk.into_iter().enumerate() {
                    v.insert(at + k, byte);
                }
            }
            _ => {
                let n = rng.below(40);
                for _ in 0..n {
                    v.push(rng.next() as u8);
                }
            }
        }
    }
    v
}

static PANICS: AtomicUsize = AtomicUsize::new(0);

#[test]
fn random_heads_and_bodies_never_panic_or_wedge_the_server() {
    std::panic::set_hook(Box::new(|_| {
        PANICS.fetch_add(1, Ordering::SeqCst);
    }));
    let dir = std::env::temp_dir().join(format!("fsf-fuzz-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (image, tmp) = (dir.join("image"), dir.join("tmp"));
    std::fs::create_dir_all(&image).unwrap();
    std::fs::create_dir_all(tmp.join("zwo/Image")).unwrap();
    std::fs::write(image.join("f.bin"), vec![7u8; 5000]).unwrap();
    let h = serve(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        image_root: image.clone(),
        tmp_root: tmp.clone(),
        idle: Duration::from_millis(100),
        max_conns: 16,
        max_requests: 5,
        rate_reread: Duration::from_millis(50),
        max_upload_file: 4096,
        max_upload_dir: 16384,
    })
    .unwrap();
    let seeds: [&[u8]; 6] = [
        b"GET /f.bin HTTP/1.1\r\nHost: x\r\nRange: bytes=1-9\r\n\r\n",
        b"HEAD /f.bin HTTP/1.1\r\nHost: x\r\nIf-Range: abc\r\n\r\n",
        b"PUT /ai_process/a.bin HTTP/1.1\r\nHost: x\r\nContent-Length: 12\r\n\r\nhello world!",
        b"PUT /ai_process/b.bin HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nExpect: 100-continue\r\n\r\nabcd",
        b"POST /ai_process HTTP/1.1\r\nHost: x\r\nContent-Type: multipart/form-data; boundary=BB\r\nContent-Length: 90\r\n\r\n--BB\r\nContent-Disposition: form-data; name=\"file\"; filename=\"z.bin\"\r\n\r\nDATA\r\n--BB--\r\n",
        b"GET /%2e%2e/%2e%2e/etc/passwd HTTP/1.1\r\nHost: x\r\nConnection: keep-alive\r\n\r\n",
    ];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..3000 {
        let pick = rng.below(seeds.len());
        let req = mutate(&mut rng, seeds[pick]);
        let mut c = TcpStream::connect(h.addr).unwrap();
        c.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
        let _ = c.write_all(&req);
        let _ = c.shutdown(Shutdown::Write);
        let mut sink = [0u8; 4096];
        while let Ok(n) = c.read(&mut sink) {
            if n == 0 {
                break;
            }
        }
    }
    // the server still answers a plain request
    let mut c = TcpStream::connect(h.addr).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    c.write_all(b"GET /f.bin HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = Vec::new();
    c.read_to_end(&mut out).unwrap();
    assert!(out.starts_with(b"HTTP/1.1 200"), "{}", String::from_utf8_lossy(&out[..out.len().min(80)]));
    // nothing escaped: the image root holds only its file; the upload dir only files within the caps
    assert_eq!(std::fs::read_dir(&image).unwrap().count(), 1);
    let total: u64 = walk(&tmp.join("zwo/Image")).iter().map(|p| std::fs::metadata(p).unwrap().len()).sum();
    assert!(total <= 16384, "{total}");
    h.stop();
    let _ = std::fs::remove_dir_all(&dir);

    // the pure functions, in process
    let valid = b"--BB\r\nContent-Disposition: form-data; name=\"x\"\r\n\r\nhi\r\n--BB\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.bin\"\r\nContent-Type: x/y\r\n\r\nPAYLOAD\r\n--BB--\r\n";
    for _ in 0..20_000 {
        let body: Vec<u8> = if rng.below(4) == 0 {
            let n = rng.below(300);
            (0..n).map(|_| rng.next() as u8).collect()
        } else {
            mutate(&mut rng, valid)
        };
        let mut out = Vec::new();
        let _ = read_file_part(&body[..], "BB", 64, &mut out);
        assert!(out.len() <= 64);
        let n = rng.below(40);
        let s: String = (0..n).map(|_| char::from_u32(rng.below(0x250) as u32).unwrap_or('x')).collect();
        let _ = resolve(Path::new("/r"), &s);
        let _ = parse_range(Some(&s), Some("e"), "e", rng.next());
        let _ = multipart_boundary(&s);
    }
    assert_eq!(PANICS.load(Ordering::SeqCst), 0, "a thread panicked");
}

fn walk(d: &Path) -> Vec<std::path::PathBuf> {
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir(d) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                v.extend(walk(&e.path()));
            } else {
                v.push(e.path());
            }
        }
    }
    v
}
