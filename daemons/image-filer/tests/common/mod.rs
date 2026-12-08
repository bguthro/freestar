#![allow(dead_code)]
use freestar_image_filer::logs::Sources;
use freestar_image_filer::methods::Env;
use freestar_image_filer::server::{bind, spawn, Options, Running};
use freestar_image_filer::store::Store;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub struct Dir(pub PathBuf);
impl Dir {
    pub fn new() -> Dir {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!("fsif-it-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&p).unwrap();
        Dir(std::fs::canonicalize(p).unwrap())
    }
    pub fn write(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        p
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct NoSources;
impl Sources for NoSources {
    fn kernel(&self) -> Option<Vec<u8>> {
        None
    }
    fn unit(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn zwo_logs(&self) -> Vec<(String, Vec<u8>)> {
        vec![]
    }
}

pub fn env(root: &Path) -> Arc<Env> {
    Arc::new(Env { store: Store::new(root.to_path_buf()), config_path: root.join("image-filer.json"), sources: Box::new(NoSources) })
}

pub fn start(root: &Path, opts: Options) -> Running {
    let l = bind("127.0.0.1:0").unwrap();
    spawn(l, env(root), opts).unwrap()
}

pub fn quick(idle_ms: u64, loopback_exempt: bool, max: usize) -> Options {
    Options { max_connections: max, idle: Duration::from_millis(idle_ms), loopback_exempt }
}

pub fn connect(r: &Running) -> TcpStream {
    let s = TcpStream::connect(r.addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s
}

/// One reply: (header, payload). Panics if the connection ends early.
pub fn read_reply(s: &mut TcpStream) -> (Vec<u8>, Vec<u8>) {
    let mut h = vec![0u8; 80];
    s.read_exact(&mut h).unwrap();
    let n = u32::from_be_bytes([h[6], h[7], h[8], h[9]]) as usize;
    let mut p = vec![0u8; n];
    s.read_exact(&mut p).unwrap();
    (h, p)
}

pub fn ask(s: &mut TcpStream, line: &str) -> (Vec<u8>, Vec<u8>) {
    s.write_all(line.as_bytes()).unwrap();
    s.write_all(b"\r\n").unwrap();
    read_reply(s)
}

/// True once the peer has closed (read returns 0 or a reset) within `within`.
pub fn closed_within(s: &mut TcpStream, within: Duration) -> bool {
    s.set_read_timeout(Some(within)).unwrap();
    let mut b = [0u8; 1];
    match s.read(&mut b) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => matches!(e.kind(), std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionAborted),
    }
}

/// A panic in any thread is counted, because release builds use `panic = "abort"`: there a panic in a connection
/// thread ends the whole daemon, while under `cargo test` it only ends that thread and the server "survives".
static PANICS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn watch_panics() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            PANICS.fetch_add(1, Ordering::SeqCst);
            previous(info);
        }));
    });
}

pub fn panic_count() -> usize {
    PANICS.load(Ordering::SeqCst)
}
