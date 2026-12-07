// SPDX-License-Identifier: GPL-3.0-or-later
//! The UDP loop: one socket on 4720, one shared line reader (R15), a reply per scan sent from the
//! listening socket to the latest datagram's source (R19). No persistent side effect (R20a).

use crate::host::Sources;
use crate::protocol::{format_timestamp, handle_line, render, LineReader, Outcome};
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// One datagram of many tiny lines must not become a flood of replies.
pub const MAX_REPLIES_PER_DATAGRAM: usize = 8;

/// A plain bind: no `SO_REUSEADDR`, so if another process holds the port this fails rather than
/// sharing it (ZWO's imager answering on the same port would split the traffic).
pub fn bind(addr: SocketAddr) -> io::Result<UdpSocket> {
    UdpSocket::bind(addr)
}

/// Answer scans until `stop` is set.
pub fn serve(sock: UdpSocket, sources: Arc<dyn Sources + Send + Sync>, start: Instant, stop: Arc<AtomicBool>) {
    // A timeout so `stop` is honoured; it also bounds how long a stuck recv can hold a restart.
    let _ = sock.set_read_timeout(Some(Duration::from_millis(250)));
    let mut reader = LineReader::new();
    let mut buf = vec![0u8; 65_535];
    while !stop.load(Ordering::Relaxed) {
        let (n, src) = match sock.recv_from(&mut buf) {
            Ok(x) => x,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => continue,
            Err(_) => {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        let mut sent = 0;
        for line in reader.feed(&buf[..n]) {
            for outcome in handle_line(&line) {
                let Outcome::Reply(reply) = outcome else { continue };
                if sent >= MAX_REPLIES_PER_DATAGRAM {
                    break;
                }
                // The sources are read for this request, not cached: a lock changed in the app
                // shows on the next scan.
                let fields = sources.read_fields();
                if let Some(body) = render(&reply, &fields, &format_timestamp(start.elapsed())) {
                    // A send error (unreachable source, port 0) is the sender's problem.
                    let _ = sock.send_to(&body, src);
                    sent += 1;
                }
            }
        }
    }
}

/// A running responder for tests: stops and joins on drop.
pub struct Running {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub fn spawn(sock: UdpSocket, sources: Arc<dyn Sources + Send + Sync>) -> io::Result<Running> {
    let addr = sock.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let (s, st) = (stop.clone(), stop.clone());
    let thread = std::thread::spawn(move || serve(sock, sources, Instant::now(), s));
    Ok(Running { addr, stop: st, thread: Some(thread) })
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
