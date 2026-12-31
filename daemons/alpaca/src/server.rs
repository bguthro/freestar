// SPDX-License-Identifier: GPL-3.0-or-later
//! The listeners the switch opens and closes: the HTTP API on TCP and discovery on UDP.
use crate::alpaca::{envelope, Reply};
use crate::config::Store;
use crate::guider::Guider;
use crate::http::{self, Request};
use serde_json::json;
use std::io::BufReader;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const MAX_CONNECTIONS: usize = 16;
const POLL: Duration = Duration::from_millis(50);

/// The one device behind `/api/v1/telescope/0/`.
pub trait Device: Send + Sync {
    /// A member's answer, or the HTTP status for a request that is not one (unknown member, unreadable value).
    fn handle(&self, member: &str, req: &Request) -> Result<Reply, u16>;
    /// The switch is going off: stop whatever a client set moving.
    /// The switch went off: stop what a client set moving, and start nothing more until `allow_motion`.
    fn stop_motion(&self);
    fn allow_motion(&self) {}
}

struct Running {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    connections: Arc<Mutex<Vec<(u64, TcpStream)>>>,
    ports: (u16, u16),
}

pub struct Service {
    store: Arc<Store>,
    http: SocketAddr,
    discovery: SocketAddr,
    device: Arc<dyn Device>,
    running: Mutex<Option<Running>>,
}

impl Service {
    pub fn new(store: Arc<Store>, http: SocketAddr, discovery: SocketAddr, device: Arc<dyn Device>) -> Arc<Service> {
        Arc::new(Service { store, http, discovery, device, running: Mutex::new(None) })
    }

    pub fn enabled(&self) -> bool {
        self.store.get().enabled
    }

    /// The bound TCP and UDP ports while listening.
    pub fn ports(&self) -> Option<(u16, u16)> {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|r| r.ports)
    }

    /// Under the hand-over stock is no longer told of the switch, so a server of its own left on is switched off and ours takes its place.
    /// True once stock has answered and, if the switch is on, we are listening; false to try again.
    pub fn take_over(&self, stock: &Guider) -> bool {
        let Ok(setting) = stock.call("get_setting", serde_json::Value::Null) else { return false };
        if setting["alpaca_enable"] == true {
            // stock takes up to 30 s to answer this, longer than the client waits; the next round sees whether it took
            let _ = stock.call("set_setting", json!({"alpaca_enable": false}));
            if self.store.update(|c| c.enabled = true).is_err() {
                return false;
            }
        }
        self.resume().is_ok()
    }

    /// At start: listen if the switch was left on.
    pub fn resume(&self) -> std::io::Result<()> {
        if self.enabled() {
            self.set_enabled(true)?;
        }
        Ok(())
    }

    pub fn set_enabled(&self, on: bool) -> std::io::Result<()> {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if on && running.is_none() {
            self.device.allow_motion();
            *running = Some(self.listen()?);
        }
        if !on {
            if let Some(r) = running.take() {
                self.device.stop_motion();
                r.stop.store(true, Ordering::SeqCst);
                for t in r.threads {
                    let _ = t.join();
                }
                for (_, c) in r.connections.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                    let _ = c.shutdown(Shutdown::Both);
                }
            }
        }
        self.store.update(|c| c.enabled = on)
    }

    fn listen(&self) -> std::io::Result<Running> {
        let tcp = TcpListener::bind(self.http)?;
        tcp.set_nonblocking(true)?;
        let udp = UdpSocket::bind(self.discovery)?;
        udp.set_read_timeout(Some(POLL))?;
        let ports = (tcp.local_addr()?.port(), udp.local_addr()?.port());
        let stop = Arc::new(AtomicBool::new(false));
        let connections: Arc<Mutex<Vec<(u64, TcpStream)>>> = Arc::default();
        let (s, c, device, id) = (stop.clone(), connections.clone(), self.device.clone(), self.store.get().unique_id);
        let accept = std::thread::Builder::new().name("alpaca-http".into()).spawn(move || accept(tcp, s, c, device, id))?;
        let s = stop.clone();
        let discovery = std::thread::Builder::new().name("alpaca-discovery".into()).spawn(move || {
            let mut buf = [0u8; 64];
            while !s.load(Ordering::SeqCst) {
                if let Ok((n, from)) = udp.recv_from(&mut buf) {
                    if buf[..n].starts_with(b"alpacadiscovery1") {
                        let _ = udp.send_to(json!({"AlpacaPort": ports.0}).to_string().as_bytes(), from);
                    }
                }
            }
        })?;
        Ok(Running { stop, threads: vec![accept, discovery], connections, ports })
    }
}

fn accept(tcp: TcpListener, stop: Arc<AtomicBool>, connections: Arc<Mutex<Vec<(u64, TcpStream)>>>, device: Arc<dyn Device>, id: String) {
    let mut next = 0;
    while !stop.load(Ordering::SeqCst) {
        let Ok((stream, _)) = tcp.accept() else {
            std::thread::sleep(POLL);
            continue;
        };
        let _ = stream.set_nonblocking(false);
        let mut open = connections.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(copy) = stream.try_clone() else { continue };
        if open.len() >= MAX_CONNECTIONS {
            continue;
        }
        next += 1;
        open.push((next, copy));
        drop(open);
        let (me, connections, device, id) = (next, connections.clone(), device.clone(), id.clone());
        let _ = std::thread::Builder::new().name("alpaca-conn".into()).spawn(move || {
            serve(stream, device.as_ref(), &id);
            connections.lock().unwrap_or_else(|e| e.into_inner()).retain(|(n, _)| *n != me);
        });
    }
}

fn serve(stream: TcpStream, device: &dyn Device, id: &str) {
    let Ok(mut out) = stream.try_clone() else { return };
    let mut input = BufReader::new(stream);
    loop {
        let (status, body) = match http::read(&mut input) {
            Ok(Some(req)) => answer(&req, device, id),
            Ok(None) => return,
            Err(http::Bad) => {
                let _ = http::write(&mut out, 400, "bad request");
                let _ = out.shutdown(Shutdown::Both);
                return;
            }
        };
        if http::write(&mut out, status, &body).is_err() {
            return;
        }
    }
}

fn answer(req: &Request, device: &dyn Device, id: &str) -> (u16, String) {
    let transaction = req.param("clienttransactionid").and_then(|v| v.parse().ok()).unwrap_or(0);
    let ok = |v| (200, envelope(&Ok(v), transaction));
    match req.path.as_str() {
        "/management/apiversions" => ok(json!([1])),
        "/management/v1/description" => ok(json!({"ServerName": "Freestar Alpaca", "Manufacturer": "Freestar", "ManufacturerVersion": env!("CARGO_PKG_VERSION"), "Location": ""})),
        "/management/v1/configureddevices" => ok(json!([{"DeviceName": "Seestar S50", "DeviceType": "Telescope", "DeviceNumber": 0, "UniqueID": id}])),
        path => match path.strip_prefix("/api/v1/") {
            None => (404, "not found".into()),
            Some(rest) => match rest.strip_prefix("telescope/0/").map(|member| device.handle(member, req)) {
                Some(Ok(reply)) => (200, envelope(&reply, transaction)),
                Some(Err(status)) => (status, "bad request".into()),
                None => (400, "no such device".into()),
            },
        },
    }
}
