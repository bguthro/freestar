// SPDX-License-Identifier: GPL-3.0-or-later
//! The two listeners and their sessions (spec R2a, R5b, R7, R7b, §Events).
//! Blocking sockets, one thread per connection, no async runtime.
use crate::install::{Installer, Verdict};
use crate::protocol::{self, BeginRecv, Parsed, ProtoError, MAX_LINE};
use crate::receive::{receive, RecvOutcome};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// R2a: at most 2 connections per port; the next is accepted and closed at once.
const MAX_CONNS: usize = 2;

pub struct Config {
    pub control: SocketAddr,
    pub upload: SocketAddr,
    pub staging: PathBuf,
    /// R2a/R7b: a connection with no received data for this long is closed (15 s).
    pub idle_conn: Duration,
    /// R7b: a receive idle for this long ends (10 s).
    pub idle_recv: Duration,
}

pub struct Handle {
    pub control_addr: SocketAddr,
    pub upload_addr: SocketAddr,
    shared: Arc<Shared>,
}

impl Handle {
    pub fn stop(self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        // Wake the two blocking accepts so they see the flag.
        let _ = TcpStream::connect_timeout(&self.control_addr, Duration::from_millis(200));
        let _ = TcpStream::connect_timeout(&self.upload_addr, Duration::from_millis(200));
    }
}

struct Arm {
    begin: BeginRecv,
}

#[derive(Default)]
struct State {
    writers: Vec<(usize, IpAddr, Arc<Mutex<TcpStream>>)>,
    waiters: Vec<(usize, IpAddr, Sender<Arm>)>,
    busy: bool,
}

struct Shared {
    cfg: Config,
    inst: Arc<dyn Installer>,
    stop: AtomicBool,
    next_id: AtomicUsize,
    state: Mutex<State>,
}

/// The items sent to `ip` (events go only to connections of the requester's host).
fn matching<T>(items: &[(usize, IpAddr, T)], ip: IpAddr) -> impl Iterator<Item = &T> {
    items.iter().filter(move |(_, i, _)| *i == ip).map(|(_, _, t)| t)
}

struct ConnGuard(Arc<AtomicUsize>);
impl Drop for ConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn serve(cfg: Config, inst: Arc<dyn Installer>) -> std::io::Result<Handle> {
    // A crashed run may have left a partial upload; nothing in staging is ours to keep.
    // Only regular files, never the directory or anything below another directory:
    // `--staging` is a command-line argument.
    std::fs::create_dir_all(&cfg.staging)?;
    for e in std::fs::read_dir(&cfg.staging)?.flatten() {
        if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let c = TcpListener::bind(cfg.control)?;
    let u = TcpListener::bind(cfg.upload)?;
    let (control_addr, upload_addr) = (c.local_addr()?, u.local_addr()?);
    let shared = Arc::new(Shared {
        cfg,
        inst,
        stop: AtomicBool::new(false),
        next_id: AtomicUsize::new(1),
        state: Mutex::new(State::default()),
    });
    spawn_accept(c, shared.clone(), control_conn);
    spawn_accept(u, shared.clone(), upload_conn);
    Ok(Handle { control_addr, upload_addr, shared })
}

fn spawn_accept(l: TcpListener, sh: Arc<Shared>, handler: fn(Arc<Shared>, TcpStream, ConnGuard)) {
    let count = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        // A blocking accept: a new connection is registered within microseconds (a client
        // that connects 4361 and sends begin_recv at once must find it), and nothing polls.
        // `Handle::stop` sets the flag and connects to wake this up.
        for conn in l.incoming() {
            if sh.stop.load(Ordering::SeqCst) {
                break;
            }
            let Ok(s) = conn else { continue };
            if count.fetch_add(1, Ordering::SeqCst) >= MAX_CONNS {
                count.fetch_sub(1, Ordering::SeqCst);
                continue; // dropped: accepted and closed at once
            }
            let (sh, g) = (sh.clone(), ConnGuard(count.clone()));
            handler(sh, s, g); // registers in this thread, then spawns its own
        }
    });
}

fn peer_ip(s: &TcpStream) -> Option<IpAddr> {
    s.peer_addr().ok().map(|a| a.ip())
}

fn write_line(w: &Mutex<TcpStream>, line: &str) {
    if let Ok(mut s) = w.lock() {
        let _ = s.write_all(line.as_bytes());
    }
}

/// Send an event line to every 4350 connection from `ip`.
fn notify(sh: &Shared, ip: IpAddr, event: &Value) {
    let line = protocol::event_line(event, &protocol::timestamp());
    let targets: Vec<_> = {
        let st = sh.state.lock().unwrap();
        matching(&st.writers, ip).cloned().collect()
    };
    for w in targets {
        write_line(&w, &line);
    }
}

fn update_working(sh: &Shared, ip: IpAddr, desc: &str) {
    notify(sh, ip, &freestar_events::updater::update("working", desc, None));
}

fn update_fail(sh: &Shared, ip: IpAddr, code: i64, error: &str) {
    notify(sh, ip, &freestar_events::updater::update("fail", "error", Some((code, error))));
}

// --- 4350 -------------------------------------------------------------------------

/// Read one request line of at most MAX_LINE bytes. `None` closes the connection.
fn read_request_line<R: BufRead>(r: &mut R) -> Option<Vec<u8>> {
    loop {
        let mut buf = Vec::new();
        let n = r.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', &mut buf).ok()?;
        if n == 0 || buf.last() != Some(&b'\n') {
            return None; // EOF, or no newline within the limit
        }
        while matches!(buf.last(), Some(b'\n' | b'\r')) {
            buf.pop();
        }
        if !buf.is_empty() {
            return Some(buf);
        }
    }
}

/// A control connection's reads: the idle time does not end them while a package is being received or installed (D114).
struct KeptWhileBusy(TcpStream, Arc<Shared>);

impl Read for KeptWhileBusy {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use std::io::ErrorKind::{TimedOut, WouldBlock};
        loop {
            match self.0.read(buf) {
                Err(e) if matches!(e.kind(), WouldBlock | TimedOut) && self.1.state.lock().unwrap().busy => {}
                r => return r,
            }
        }
    }
}

fn control_conn(sh: Arc<Shared>, stream: TcpStream, _g: ConnGuard) {
    let Some(ip) = peer_ip(&stream) else { return };
    let _ = stream.set_read_timeout(Some(sh.cfg.idle_conn));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let Ok(wclone) = stream.try_clone() else { return };
    let writer = Arc::new(Mutex::new(wclone));
    write_line(&writer, &protocol::greeting(&protocol::timestamp())); // R2
    let id = sh.next_id.fetch_add(1, Ordering::SeqCst);
    sh.state.lock().unwrap().writers.push((id, ip, writer.clone()));
    std::thread::spawn(move || {
        let _g = _g;
        let mut rd = BufReader::new(KeptWhileBusy(stream, sh.clone()));
        while let Some(line) = read_request_line(&mut rd) {
            let reply = match protocol::parse_line(&line) {
                Parsed::Request(r) => handle(&sh, ip, r),
                Parsed::Invalid { id } => {
                    let e = ProtoError { code: 100, text: "invalid request".into() };
                    protocol::reply_err(None, &id, &e, &protocol::timestamp())
                }
            };
            write_line(&writer, &reply);
        }
        sh.state.lock().unwrap().writers.retain(|(i, _, _)| *i != id);
    });
}

fn handle(sh: &Shared, ip: IpAddr, r: protocol::Request) -> String {
    let ts = protocol::timestamp();
    match r.method.as_str() {
        "test_connection" => protocol::reply_ok(&r.method, &r.id, json!("server connected!"), &ts),
        // R3, R4: always result 0. (We do not abort a running receive: it ends by its own 10 s idle limit.)
        "stop_recv" => protocol::reply_ok(&r.method, &r.id, json!(0), &ts),
        "begin_recv" => match begin_recv(sh, ip, r.params.as_ref()) {
            Ok(()) => protocol::reply_ok(&r.method, &r.id, json!(0), &ts),
            Err(e) => protocol::reply_err(Some(&r.method), &r.id, &e, &ts),
        },
        // Includes trigger_test_crash and the 9.75 ota_* methods (design non-goals).
        _ => {
            let e = ProtoError { code: 103, text: "method not found".into() };
            protocol::reply_err(Some(&r.method), &r.id, &e, &ts)
        }
    }
}

fn begin_recv(sh: &Shared, ip: IpAddr, params: Option<&Value>) -> Result<(), ProtoError> {
    let b = protocol::parse_begin_recv(params)?;
    if sh.state.lock().unwrap().busy {
        return Err(ProtoError { code: 524, text: "receive is already running".into() });
    }
    if Path::new(&sh.cfg.staging).join(&b.file_name).exists() {
        return Err(ProtoError { code: 258, text: "fail to create file".into() });
    }
    // R5b: the caller's own 4361 connection must exist; one receive or update at a time.
    // A client that connects 4361 and sends begin_recv at once can arrive before the
    // accept loop has registered the connection, so wait for it briefly (at most 1 s).
    let mut waited = 0;
    loop {
        let mut st = sh.state.lock().unwrap();
        if st.busy {
            return Err(ProtoError { code: 524, text: "receive is already running".into() });
        }
        // The newest connection from this host: an older one may be abandoned. It leaves the
        // list as it is armed, so nothing can arm it twice, and (C1) a waiter that is timing
        // out sees the Arm in its own channel under this same lock.
        if let Some(idx) = st.waiters.iter().rposition(|(_, i, _)| *i == ip) {
            let (_, _, tx) = st.waiters.remove(idx);
            st.busy = true;
            if tx.send(Arm { begin: b }).is_err() {
                st.busy = false;
                return Err(ProtoError { code: 524, text: "binary port is not connected".into() });
            }
            return Ok(());
        }
        drop(st);
        waited += 1;
        if waited > 100 {
            return Err(ProtoError { code: 524, text: "binary port is not connected".into() });
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

// --- 4361 -------------------------------------------------------------------------

fn upload_conn(sh: Arc<Shared>, mut stream: TcpStream, _g: ConnGuard) {
    let Some(ip) = peer_ip(&stream) else { return };
    let (tx, rx) = channel();
    let id = sh.next_id.fetch_add(1, Ordering::SeqCst);
    // Registered before the thread starts, so a begin_recv sent right after connect finds it.
    sh.state.lock().unwrap().waiters.push((id, ip, tx));
    std::thread::spawn(move || {
        let _g = _g;
        // R2a: a connection that is never armed is closed after the idle time. Meanwhile watch
        // for the client closing it, so a dead connection never sits in the list to be armed.
        let _ = stream.set_read_timeout(Some(Duration::from_millis(1)));
        let start = Instant::now();
        let arm = loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(arm) => break Some(arm),
                Err(RecvTimeoutError::Disconnected) => break leave(&sh, id, &rx),
                Err(RecvTimeoutError::Timeout) => {
                    let mut b = [0u8; 1];
                    let gone = matches!(stream.peek(&mut b), Ok(0));
                    if gone || start.elapsed() >= sh.cfg.idle_conn {
                        break leave(&sh, id, &rx);
                    }
                }
            }
        };
        if let Some(arm) = arm {
            let _ = stream.set_read_timeout(Some(sh.cfg.idle_recv));
            run_upload(&sh, &mut stream, arm.begin, ip);
        }
    });
}

/// Leave the waiting list. Under the state lock, so an Arm that a begin_recv sent just before
/// is found here and run (C1: it used to be dropped, leaving `busy` set for good).
fn leave(sh: &Shared, id: usize, rx: &Receiver<Arm>) -> Option<Arm> {
    let mut st = sh.state.lock().unwrap();
    st.waiters.retain(|(i, _, _)| *i != id);
    rx.try_recv().ok()
}

fn run_upload(sh: &Shared, stream: &mut TcpStream, b: BeginRecv, ip: IpAddr) {
    let run_update = b.run_update;
    let outcome = receive(stream, &b, &sh.cfg.staging, sh.cfg.idle_recv);
    let finished = |sh: &Shared| sh.state.lock().unwrap().busy = false;
    match outcome {
        RecvOutcome::Failed(why) => {
            // R7a: the Receive state string, and the result code for the Update.
            let (state, code) = match why {
                "recv timeout" => ("recv timeout", 204),
                "md5 verify_fail" => ("md5 verify_fail", 525),
                "fail to create file" => ("recv interrupted", 201),
                _ => ("recv interrupted", 525),
            };
            notify(sh, ip, &freestar_events::updater::receive(state));
            update_fail(sh, ip, code, state);
            finished(sh);
        }
        RecvOutcome::Complete { path } => {
            notify(sh, ip, &freestar_events::updater::receive("complete")); // R7, before the gate
            if !run_update {
                // R5c: run_update gates installation. We keep nothing we were not asked to install.
                let _ = std::fs::remove_file(&path);
                finished(sh);
                return;
            }
            match sh.inst.check(&path) {
                Verdict::Refused(why) => {
                    update_fail(sh, ip, 525, &why);
                    let _ = std::fs::remove_file(&path);
                    finished(sh);
                }
                Verdict::Freestar => {
                    update_working(sh, ip, "copy file"); // R8 markers
                    update_working(sh, ip, "write disk");
                    match sh.inst.install(&path) {
                        Err(e) => {
                            update_fail(sh, ip, 525, &e);
                            let _ = std::fs::remove_file(&path);
                            finished(sh);
                        }
                        Ok(()) => {
                            let _ = std::fs::remove_file(&path);
                            update_working(sh, ip, "restart server");
                            // R9: the connections drop; busy stays set until the unit is gone,
                            // unless the reboot itself fails: then say so and take the next upload.
                            if let Err(e) = sh.inst.reboot() {
                                update_fail(sh, ip, 525, &format!("reboot failed: {e}"));
                                finished(sh);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nop;
    impl Installer for Nop {
        fn check(&self, _: &Path) -> Verdict {
            Verdict::Freestar
        }
        fn install(&self, _: &Path) -> Result<(), String> {
            Ok(())
        }
        fn reboot(&self) -> Result<(), String> {
            Ok(())
        }
    }

    fn shared() -> Shared {
        let staging = std::env::temp_dir().join(format!("fsu-unit-{}", std::process::id()));
        Shared {
            cfg: Config {
                control: "127.0.0.1:0".parse().unwrap(),
                upload: "127.0.0.1:0".parse().unwrap(),
                staging,
                idle_conn: Duration::from_millis(50),
                idle_recv: Duration::from_millis(50),
            },
            inst: Arc::new(Nop),
            stop: AtomicBool::new(false),
            next_id: AtomicUsize::new(1),
            state: Mutex::new(State::default()),
        }
    }

    #[test]
    fn an_arm_that_lands_as_the_waiter_leaves_is_run() {
        // C1, deterministically: begin_recv arms the waiter (taking it off the list and setting
        // `busy`), and only then does the timed-out waiter call `leave`. It must find the Arm,
        // not drop it with `busy` still set.
        let sh = shared();
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        let (tx, rx) = channel();
        sh.state.lock().unwrap().waiters.push((7, ip, tx));
        let p = json!({"file_name": "air", "run_update": true, "file_len": 10, "md5": "x"});
        begin_recv(&sh, ip, Some(&p)).unwrap();
        assert!(sh.state.lock().unwrap().busy);
        let arm = leave(&sh, 7, &rx);
        assert!(arm.is_some(), "the Arm was dropped");
        assert!(sh.state.lock().unwrap().waiters.is_empty());
    }

    #[test]
    fn begin_recv_arms_the_newest_connection_and_takes_it_off_the_list() {
        let sh = shared();
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        let (tx1, rx1) = channel();
        let (tx2, rx2) = channel();
        {
            let mut st = sh.state.lock().unwrap();
            st.waiters.push((1, ip, tx1));
            st.waiters.push((2, ip, tx2));
        }
        let p = json!({"file_name": "air", "run_update": true, "file_len": 10, "md5": "x"});
        begin_recv(&sh, ip, Some(&p)).unwrap();
        assert!(rx2.try_recv().is_ok());
        assert!(rx1.try_recv().is_err());
        assert_eq!(sh.state.lock().unwrap().waiters.len(), 1);
    }

    #[test]
    fn events_go_only_to_the_requesters_host() {
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();
        let items = vec![(1, a, "a1"), (2, b, "b"), (3, a, "a2")];
        assert_eq!(matching(&items, a).copied().collect::<Vec<_>>(), vec!["a1", "a2"]);
        assert_eq!(matching(&items, b).copied().collect::<Vec<_>>(), vec!["b"]);
        assert_eq!(matching(&items, "10.0.0.3".parse().unwrap()).count(), 0);
    }
}
