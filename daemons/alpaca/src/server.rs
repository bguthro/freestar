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
use std::time::{Duration, Instant};

const MAX_CONNECTIONS: usize = 64;
const POLL: Duration = Duration::from_millis(50);

/// Each open connection: its number, a handle to close it by, and when it last asked something.
type Connections = Arc<Mutex<Vec<(u64, TcpStream, Arc<Mutex<Instant>>)>>>;

/// One device behind `/api/v1/<type>/0/`.
pub trait Device: Send + Sync {
    /// The type in its URL and the type it is listed as.
    fn kind(&self) -> (&'static str, &'static str) {
        ("telescope", "Telescope")
    }
    /// The camera is taken: the front then keeps the app off it.
    fn exposing(&self) -> bool {
        false
    }
    /// The app needs the camera for a little while yet.
    fn hold(&self, _time: std::time::Duration) {}
    /// `imagearray`: the content type and body, built here as it is too large to pass as a value.
    fn image(&self, _req: &Request) -> Option<(&'static str, Vec<u8>)> {
        None
    }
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
    connections: Connections,
    ports: (u16, u16),
}

pub struct Service {
    store: Arc<Store>,
    http: SocketAddr,
    discovery: SocketAddr,
    devices: Arc<[Arc<dyn Device>]>,
    running: Mutex<Option<Running>>,
    /// See `set_by_the_user`.
    asked: AtomicBool,
}

impl Service {
    pub fn new(store: Arc<Store>, http: SocketAddr, discovery: SocketAddr, devices: Vec<Arc<dyn Device>>) -> Arc<Service> {
        Arc::new(Service { store, http, discovery, devices: devices.into(), running: Mutex::new(None), asked: AtomicBool::new(false) })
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
            if !self.asked.load(Ordering::SeqCst) && self.store.update(|c| c.enabled = true).is_err() {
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

    /// Whether a camera exposure of ours is running.
    pub fn exposing(&self) -> bool {
        self.devices.iter().any(|d| d.exposing())
    }

    /// The switch was set through the front: what was asked then is not to be undone by the take-over at start.
    pub fn set_by_the_user(&self) {
        self.asked.store(true, Ordering::SeqCst);
    }

    pub fn hold(&self, time: std::time::Duration) {
        self.devices.iter().for_each(|d| d.hold(time));
    }

    pub fn set_enabled(&self, on: bool) -> std::io::Result<()> {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if on && running.is_none() {
            self.devices.iter().for_each(|d| d.allow_motion());
            *running = Some(self.listen()?);
        }
        if !on {
            if let Some(r) = running.take() {
                self.devices.iter().for_each(|d| d.stop_motion());
                r.stop.store(true, Ordering::SeqCst);
                for t in r.threads {
                    let _ = t.join();
                }
                for (_, c, _) in r.connections.lock().unwrap_or_else(|e| e.into_inner()).iter() {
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
        let connections: Connections = Arc::default();
        let (s, c, devices, id) = (stop.clone(), connections.clone(), self.devices.clone(), self.store.get().unique_id);
        let accept = std::thread::Builder::new().name("alpaca-http".into()).spawn(move || accept(tcp, s, c, devices, id))?;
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

fn accept(tcp: TcpListener, stop: Arc<AtomicBool>, connections: Connections, devices: Arc<[Arc<dyn Device>]>, id: String) {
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
            // the one quiet longest makes room, so clients that left their connections open do not lock out a new one
            let quietest = (0..open.len()).min_by_key(|&i| *open[i].2.lock().unwrap_or_else(|e| e.into_inner()));
            if let Some(i) = quietest {
                let _ = open.remove(i).1.shutdown(Shutdown::Both);
            }
        }
        next += 1;
        let asked = Arc::new(Mutex::new(Instant::now()));
        open.push((next, copy, asked.clone()));
        drop(open);
        let (me, connections, devices, id) = (next, connections.clone(), devices.clone(), id.clone());
        let _ = std::thread::Builder::new().name("alpaca-conn".into()).spawn(move || {
            serve(stream, &devices, &id, &asked);
            connections.lock().unwrap_or_else(|e| e.into_inner()).retain(|(n, _, _)| *n != me);
        });
    }
}

fn serve(stream: TcpStream, devices: &[Arc<dyn Device>], id: &str, asked: &Mutex<Instant>) {
    let Ok(mut out) = stream.try_clone() else { return };
    let mut input = BufReader::new(stream);
    loop {
        let (status, kind, body) = match http::read(&mut input) {
            Ok(Some(req)) => {
                *asked.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
                answer(&req, devices, id)
            }
            Ok(None) => return,
            Err(http::Bad) => {
                let _ = http::write(&mut out, 400, "text/plain", b"bad request");
                let _ = out.shutdown(Shutdown::Both);
                return;
            }
        };
        // a client that stops reading does not hold the connection
        let _ = out.set_write_timeout(Some(http::IDLE));
        if http::write(&mut out, status, kind, &body).is_err() {
            return;
        }
    }
}

fn answer(req: &Request, devices: &[Arc<dyn Device>], id: &str) -> (u16, &'static str, Vec<u8>) {
    const JSON: &str = "application/json; charset=utf-8";
    let transaction = req.param("clienttransactionid").and_then(|v| v.parse().ok()).unwrap_or(0);
    let ok = |v| (200, JSON, envelope(&Ok(v), transaction).into_bytes());
    let refused = |status, text: &str| (status, "text/plain", text.as_bytes().to_vec());
    match req.path.as_str() {
        "/management/apiversions" => ok(json!([1])),
        "/management/v1/description" => ok(json!({"ServerName": "Freestar Alpaca", "Manufacturer": "Freestar", "ManufacturerVersion": env!("CARGO_PKG_VERSION"), "Location": ""})),
        "/management/v1/configureddevices" => {
            let listed: Vec<_> = devices
                .iter()
                .map(|d| {
                    let (url, kind) = d.kind();
                    // the telescope keeps the ID it had when it was the only device
                    let unique = if url == "telescope" { id.to_string() } else { format!("{id}-{url}") };
                    json!({"DeviceName": "Seestar S50", "DeviceType": kind, "DeviceNumber": 0, "UniqueID": unique})
                })
                .collect();
            ok(json!(listed))
        }
        path => {
            let Some((url, member)) = path.strip_prefix("/api/v1/").and_then(|r| r.split_once("/0/")) else {
                return refused(if path.starts_with("/api/v1/") { 400 } else { 404 }, "not found");
            };
            let Some(device) = devices.iter().find(|d| d.kind().0 == url) else { return refused(400, "no such device") };
            if member == "imagearray" && req.method == "GET" {
                if let Some((kind, body)) = device.image(req) {
                    return (200, kind, body);
                }
            }
            match device.handle(member, req) {
                Ok(reply) => (200, JSON, envelope(&reply, transaction).into_bytes()),
                Err(status) => refused(status, "bad request"),
            }
        }
    }
}
