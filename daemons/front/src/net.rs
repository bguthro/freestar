// SPDX-License-Identifier: GPL-3.0-or-later
//! Sockets around `ClientSession`: one accept loop, a client cap, and per client one loopback connection to the imager
//! with a reader thread for each side, plus, once a request routes there, one to `freestar-system` with its own reader
//! (`dispatch` decides where each request goes). Closing the client or the imager side shuts everything down, and the
//! client's slot is held until every reader has finished; losing `freestar-system` only routes the client to the
//! imager. Logs peer addresses and close reasons, never line contents.
use crate::guest::{Roster, Verdict};
use crate::config::{Config, MAX_CLIENTS_LIMIT};
use crate::dispatch::{Act, CameraPaths, Dispatch};
use crate::events::{self, Hub, Listener};
use crate::route::Routes;
use crate::session::{ClientSession, Out};
use rsa::RsaPublicKey;
use freestar_telemetry::Registry;
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The guider daemon's own port, for a goto's slews.
const GUIDER: crate::mount::Mount = crate::mount::Mount(SocketAddr::V4(std::net::SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, 4400)), crate::mount::SLEW_LIMIT);

/// The longest line either side may send, without its CRLF: the largest `rpc1:` record (a 2,097,204-byte decoded record
/// in base64). A longer line closes the connection.
pub const MAX_LINE: usize = 5 + 4 * 2_097_204_usize.div_ceil(3);

/// One client request for the camera daemons: whether it was a batch, and each element's daemon socket and request.
type CameraJob = (bool, Vec<(std::path::PathBuf, serde_json::Value)>, Vec<(std::path::PathBuf, serde_json::Value)>);

/// The camera requests one client may have waiting for its worker; past this the connection is closed.
const MAX_CAMERA_QUEUE: usize = 256;

/// The least time between two log lines about a refused client.
const REFUSAL_LOG_GAP: Duration = Duration::from_secs(60);

/// How long the imager may take to accept the loopback connection.
const UPSTREAM_CONNECT: Duration = Duration::from_secs(2);
/// A write that makes no progress for this long (a peer that stopped reading) closes the connection.
pub(crate) const WRITE_STALL: Duration = Duration::from_secs(30);

pub struct ServeOptions {
    /// A client that sends no bytes for this long is closed, verified or not (seestar-spec
    /// `spec/control/session-handshake/liveness-and-ordering.md` R40, R41). Any received bytes renew it.
    pub idle: Duration,
    /// How long a write-through waits for the stock imager's reply before the client gets the stock timeout error.
    pub write_through: Duration,
    /// How often, while the camera hand-over is on, the camera daemons are asked for their events.
    pub event_poll: Duration,
    /// The most one camera request (or batch) may take at the daemons.
    pub camera_timeout: Duration,
    /// Where the counters go (`--metrics`); `None` counts nothing.
    pub metrics: Option<Arc<Registry>>,
    /// Tests only: take a client from this machine for a phone.
    pub loopback_is_external: bool,
}

impl Default for ServeOptions {
    fn default() -> Self {
        ServeOptions { idle: Duration::from_secs(15), write_through: Duration::from_secs(10), event_poll: Duration::from_millis(500), camera_timeout: crate::backend::CALL_TIMEOUT, metrics: None, loopback_is_external: false }
    }
}

pub fn serve(listener: TcpListener, cfg: Config, key: Arc<RsaPublicKey>) -> io::Result<()> {
    serve_with(listener, cfg, key, ServeOptions::default())
}

/// Numbers the clients of this process, for the debug recording.
static CLIENTS: AtomicUsize = AtomicUsize::new(1);

/// A counted slot (a client, or a refused client being drained), released when dropped.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Accepts clients for ever. Each holds a slot from accept until both of its connections are closed; one past
/// `cfg.max_clients` gets the stock connection-limit Alert and is closed.
pub fn serve_with(listener: TcpListener, cfg: Config, key: Arc<RsaPublicKey>, opts: ServeOptions) -> io::Result<()> {
    let active = Arc::new(AtomicUsize::new(0));
    let drainers = Arc::new(AtomicUsize::new(0));
    let routes = Arc::new(Routes::load(&cfg.classification, &cfg.to_stock).with_stack_routes(&cfg.stack_routes));
    let camera = CameraPaths { flag: cfg.handover_flag.clone(), stack: cfg.stack.clone(), view: cfg.view.clone(), optics: cfg.optics.clone(), alpaca: cfg.alpaca.clone(), usb: cfg.usb.clone() };
    let hub = Arc::new(Hub::default());
    let _ = hub.stock.set(cfg.upstream);
    let _ = hub.optics.set(cfg.optics.clone());
    {
        let (flag, stack, view, hub, every) = (cfg.handover_flag.clone(), cfg.stack.clone(), cfg.view.clone(), hub.clone(), opts.event_poll);
        let optics = cfg.optics.clone();
        if let Err(e) = std::thread::Builder::new().name("front-events".into()).spawn(move || events::run(flag, stack, view, optics, hub, every)) {
            crate::warn_once("events", &format!("no thread for camera events: {e}"));
        }
    }
    {
        let (flag, stack, view, hub) = (cfg.handover_flag.clone(), cfg.stack.clone(), cfg.view.clone(), hub.clone());
        let state = std::path::PathBuf::from("/home/pi/freestar/lamps.json");
        if let Err(e) = std::thread::Builder::new().name("front-lamps".into()).spawn(move || crate::lamps::run(flag, stack, view, state, hub)) {
            crate::warn_once("lamps", &format!("no thread for the lamps: {e}"));
        }
    }
    {
        let (hub, alpaca) = (hub.clone(), cfg.alpaca.clone());
        let spawned = std::thread::Builder::new().name("front-hold".into()).spawn(move || loop {
            crate::backend::hold_alpaca(&hub, &alpaca);
            std::thread::sleep(std::time::Duration::from_millis(500));
        });
        if let Err(e) = spawned {
            crate::warn_once("hold", &format!("no thread to hold Alpaca off the camera: {e}"));
        }
    }
    let ctx = Ctx { upstream: cfg.upstream, system: cfg.system, routes, idle: opts.idle, write_through: opts.write_through, camera, hub, camera_timeout: opts.camera_timeout, recorder: crate::recorder::Recorder::open_if_enabled(&cfg.record_flag, &cfg.record_dir).map(Arc::new), dither_speed_per_pixel: cfg.dither_speed_per_pixel, ra_wobble_period_s: cfg.ra_wobble_period_s, metrics: opts.metrics.clone(), roster: Arc::new(Roster::new(cfg.guest_flag.clone(), cfg.guest_fence.clone(), opts.loopback_is_external)) };
    let roster = ctx.roster.clone();
    let mut refusal_logged = None;
    for conn in listener.incoming() {
        let client = match conn {
            Ok(c) => c,
            Err(e) => {
                // out of descriptors and the like: do not spin
                crate::warn_once("accept", &format!("accept failed: {e}"));
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let peer = client.peer_addr().map_or_else(|_| "unknown peer".to_owned(), |p| p.to_string());
        // stock's guest mode admits 8 clients
        let limit = if roster.on() { MAX_CLIENTS_LIMIT } else { cfg.max_clients };
        if active.fetch_add(1, Ordering::SeqCst) >= limit {
            active.fetch_sub(1, Ordering::SeqCst);
            // a client that keeps retrying would fill the journal
            if crate::log_due(&mut refusal_logged, Instant::now(), REFUSAL_LOG_GAP) {
                eprintln!("freestar-front: {peer} refused: {} clients already connected (a refusal is logged once a minute)", limit);
            }
            if let Some(r) = &ctx.metrics {
                crate::metrics::refused(r);
            }
            refuse(client, &drainers);
            continue;
        }
        if let Some(r) = &ctx.metrics {
            crate::metrics::clients(r, active.load(Ordering::SeqCst));
        }
        let (slot, still) = (Slot(active.clone()), active.clone());
        let (ctx, key) = (ctx.clone(), key.clone());
        let spawned = std::thread::Builder::new().name("front-client".into()).spawn(move || {
            let reason = relay(client, &ctx, &peer, key);
            eprintln!("freestar-front: {peer} closed: {reason}");
            drop(slot);
            if let Some(r) = &ctx.metrics {
                crate::metrics::clients(r, still.load(Ordering::SeqCst));
            }
        });
        if let Err(e) = spawned {
            eprintln!("freestar-front: no thread for a client: {e}");
        }
    }
    Ok(())
}

/// How long, and how many bytes, a refused client's input is read and dropped after the Alert.
const REFUSE_DRAIN: Duration = Duration::from_secs(1);
const REFUSE_DRAIN_BYTES: usize = 64 * 1024;
/// Refused clients being drained at once; past this, a refusal closes at once.
const REFUSE_DRAINERS: usize = 4;

/// The stock connection-limit event (seestar-spec `spec/control/session-handshake.md` R4), then close. The app speaks
/// as soon as it connects; closing with its request unread would send a reset, which on Linux can discard the Alert
/// before the app reads it. So the write side is shut (a FIN after the Alert) and the input drained briefly, off the
/// accept thread, before the socket is dropped.
fn refuse(mut client: TcpStream, drainers: &Arc<AtomicUsize>) {
    let alert = crate::backend::event_line(&freestar_events::system::alert_connection_limit()).map(|l| l + "\r\n").unwrap_or_default();
    let _ = client.set_write_timeout(Some(Duration::from_secs(1)));
    let _ = client.write_all(alert.as_bytes());
    let _ = client.shutdown(Shutdown::Write);
    if drainers.fetch_add(1, Ordering::SeqCst) >= REFUSE_DRAINERS {
        drainers.fetch_sub(1, Ordering::SeqCst);
        return;
    }
    let slot = Slot(drainers.clone());
    let _ = std::thread::Builder::new().name("front-refuse".into()).spawn(move || {
        let _slot = slot;
        let end = Instant::now() + REFUSE_DRAIN;
        let (mut buf, mut total) = ([0u8; 4096], 0);
        while let Some(left) = end.checked_duration_since(Instant::now()).filter(|t| !t.is_zero()) {
            if client.set_read_timeout(Some(left)).is_err() {
                break;
            }
            match io::Read::read(&mut client, &mut buf) {
                Ok(0) => break,
                Ok(n) if total + n < REFUSE_DRAIN_BYTES => total += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                _ => break,
            }
        }
    });
}

/// What every client needs from the config and options.
#[derive(Clone)]
struct Ctx {
    roster: Arc<Roster>,
    upstream: SocketAddr,
    system: SocketAddr,
    routes: Arc<Routes>,
    idle: Duration,
    write_through: Duration,
    camera: CameraPaths,
    hub: Arc<Hub>,
    camera_timeout: Duration,
    /// The debug session recording, when its flag existed at start.
    recorder: Option<Arc<crate::recorder::Recorder>>,
    dither_speed_per_pixel: f64,
    ra_wobble_period_s: f64,
    metrics: Option<Arc<Registry>>,
}

/// What a client's threads share: the session and the client's writer, under one lock so sealed lines are written in
/// counter order, and the upstream side. The first close reason wins.
struct Shared {
    session: Mutex<(ClientSession, TcpStream)>,
    reason: OnceLock<String>,
    client: TcpStream,
    upstream: TcpStream,
    dispatch: Dispatch,
    /// The `freestar-system` reader and the write-through timer, joined before the slot is released.
    threads: Mutex<Vec<JoinHandle<()>>>,
    /// The camera requests waiting for the one worker, in the order the client sent them.
    camera_q: Mutex<std::collections::VecDeque<CameraJob>>,
    camera_cv: std::sync::Condvar,
    camera_worker: std::sync::atomic::AtomicBool,
    camera_timeout: Duration,
    hub: Arc<Hub>,
    recorder: Option<Arc<crate::recorder::Recorder>>,
    dither_speed_per_pixel: f64,
    ra_wobble_period_s: f64,
    client_no: u64,
    roster: Arc<Roster>,
    /// The counters and the table that says which method names may label them.
    metrics: Option<(Arc<Registry>, Arc<Routes>)>,
}

impl Listener for Shared {
    /// A camera event for this client, as a stock line from upstream; false once the connection is closing.
    fn deliver(&self, line: &str) -> bool {
        self.to_client(line).is_some()
    }

    fn kick(&self) {
        self.close("guest mode turned off");
    }
}

impl Shared {
    /// A stock-format line for the client, sealed and written (the one place every line the app receives passes), recorded first when recording.
    fn to_client(&self, line: &str) -> Option<Vec<String>> {
        let filled = self.roster.reply(self.client_no, line);
        let line = filled.as_deref().unwrap_or(line);
        if let Some(r) = &self.recorder {
            r.record(self.client_no, false, line);
        }
        if let Some((registry, routes)) = &self.metrics {
            crate::metrics::reply(registry, routes, line);
        }
        self.step(|s| s.from_upstream(line))
    }

    /// Records why and shuts every connection down, which ends every reader.
    fn close(&self, reason: impl Into<String>) {
        let _ = self.reason.set(reason.into());
        let _ = self.client.shutdown(Shutdown::Both);
        let _ = self.upstream.shutdown(Shutdown::Both);
        self.dispatch.shutdown();
        // under the queue lock: a worker that has checked `reason` but not yet waited holds it, so the notify cannot fall between the two (review R23)
        drop(self.camera_q.lock().unwrap_or_else(|e| e.into_inner()));
        self.camera_cv.notify_all();
    }

    /// Carries out dispatch acts; false once the connection is closing.
    fn run(self: &Arc<Self>, acts: Vec<Act>) -> bool {
        for act in acts {
            match act {
                Act::Deliver(line) => {
                    if self.to_client(&line).is_none() {
                        return false;
                    }
                }
                Act::Close(why) => {
                    self.close(why);
                    return false;
                }
                Act::SystemReader(sock) => {
                    let sh = self.clone();
                    match std::thread::Builder::new().name("front-system".into()).spawn(move || sh.read_system(sock)) {
                        Ok(t) => self.threads.lock().unwrap_or_else(|e| e.into_inner()).push(t),
                        Err(_) => {
                            if !self.run(self.dispatch.system_lost("no thread for its reader")) {
                                return false;
                            }
                        }
                    }
                }
                Act::Complete(id, method) => {
                    if !self.run(self.dispatch.complete(&id, &method)) {
                        return false;
                    }
                }
                Act::Release => {
                    if !self.run(self.dispatch.release()) {
                        return false;
                    }
                }
                Act::Camera { batch, items, prelude } => {
                    if self.reason.get().is_some() {
                        return false;
                    }
                    {
                        let mut q = self.camera_q.lock().unwrap_or_else(|e| e.into_inner());
                        if q.len() >= MAX_CAMERA_QUEUE {
                            drop(q);
                            self.close("too many camera requests waiting");
                            return false;
                        }
                        q.push_back((batch, items, prelude));
                    }
                    self.camera_cv.notify_one();
                    if !self.camera_worker.swap(true, Ordering::SeqCst) {
                        let sh = self.clone();
                        match std::thread::Builder::new().name("front-camera".into()).spawn(move || sh.camera_worker()) {
                            Ok(t) => self.threads.lock().unwrap_or_else(|e| e.into_inner()).push(t),
                            Err(_) => {
                                self.close("no thread for camera requests");
                                return false;
                            }
                        }
                    }
                }
                Act::StartTimer => {
                    let sh = self.clone();
                    let spawned = std::thread::Builder::new().name("front-timer".into()).spawn(move || {
                        sh.dispatch.run_timer(|acts| {
                            sh.run(acts);
                        })
                    });
                    match spawned {
                        Ok(t) => self.threads.lock().unwrap_or_else(|e| e.into_inner()).push(t),
                        Err(_) => {
                            self.close("no thread for the write-through timer");
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    /// The camera worker: one per client, answering its camera requests one at a time in the order they came (a stop then a start must
    /// stay in that order at the daemons), until the connection closes.
    fn camera_worker(self: &Arc<Self>) {
        loop {
            let job = {
                let mut q = self.camera_q.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if self.reason.get().is_some() {
                        return;
                    }
                    if let Some(j) = q.pop_front() {
                        break j;
                    }
                    q = self.camera_cv.wait(q).unwrap_or_else(|e| e.into_inner());
                }
            };
            let alpaca = || self.dispatch.handover().and_then(|c| crate::backend::alpaca_busy(&c.alpaca, &job.1, &job.2));
            if let Some(lines) = crate::goto::busy(&self.hub, &job.1, &job.2).or_else(alpaca) {
                if !self.run(crate::backend::as_sent(job.0, lines).into_iter().map(Act::Deliver).collect()) {
                    return;
                }
                continue;
            }
            // a stop of the live view, the app's or the front's own before a stack, cancels a restart of it that is still under way
            if !job.2.is_empty() || job.1.iter().any(|(_, r)| crate::goto::stops_the_view(r)) {
                self.hub.view_stopped();
            }
            for (_, r) in &job.1 {
                self.hub.remember_target(r);
            }
            // a view or a plan the app asks for takes the place of a view an autofocus was going to give back
            if job.1.iter().any(|(_, r)| matches!(r["method"].as_str(), Some("iscope_start_view" | "set_view_plan"))) {
                self.hub.take_after_focus();
            }
            // the app's autofocus takes the camera from the live view (the prelude), which comes back when the sweep ends
            let mut focus_from = None;
            if let ([(_, request)], [(view, _)]) = (job.1.as_slice(), job.2.as_slice()) {
                if request["method"] == "start_auto_focuse" && !crate::initialize::for_scenery("start_auto_focuse", view) {
                    if let Some(params) = crate::initialize::live_view(view) {
                        self.hub.restore_after_focus(params);
                        focus_from = Some(view.clone());
                    }
                }
            }
            // a continuous capture has a sequence of its own (wheel, dark or focus) before the frames
            let initialized = match (job.0, job.1.as_slice(), self.upstream.peer_addr()) {
                (false, [(stack, request)], Ok(stock)) if request.get("method").and_then(|m| m.as_str()) == Some("iscope_start_stack") => {
                    crate::initialize::begin(request, stack, &job.2, stock, &self.hub, Some(crate::dither::Dither { mount: GUIDER, speed_per_pixel: self.dither_speed_per_pixel, wobble_period: self.ra_wobble_period_s }))
                }
                (false, [(view, request)], Ok(stock)) if request.get("method").and_then(|m| m.as_str()) == Some("iscope_start_view") => {
                    self.dispatch.handover().and_then(|c| match crate::mosaic::plan_request(request, &|| {
                        crate::initialize::stock_call(stock, "get_setting", serde_json::json!({}))?["exp_ms"]["stack_l"].as_u64()
                    }) {
                        // a mosaic is a plan of its centers
                        Some(plan) => crate::plan::begin(&plan, crate::plan::live_env(&c.view, &c.stack, GUIDER, stock, &self.hub), &self.hub),
                        None => crate::goto::begin(request, view, &c.stack, GUIDER, &self.hub).or_else(|| crate::initialize::start_view(request, &c.stack, view, stock, &self.hub)),
                    })
                }
                (false, [(view, request)], _) if request.get("method").and_then(|m| m.as_str()) == Some("start_polar_align") => {
                    self.dispatch.handover().and_then(|c| crate::polar_run::begin(request, view, &c.stack, GUIDER, &self.hub))
                }
                (false, [(_, request)], _) if matches!(request.get("method").and_then(|m| m.as_str()), Some("stop_polar_align" | "pause_polar_align")) => Some(crate::polar_run::stop(request, GUIDER, &self.hub)),
                (false, [(_, request)], Ok(stock)) if request.get("method").and_then(|m| m.as_str()) == Some("set_view_plan") => {
                    self.dispatch.handover().and_then(|c| crate::plan::begin(request, crate::plan::live_env(&c.view, &c.stack, GUIDER, stock, &self.hub), &self.hub))
                }
                (false, [(_, request)], _) if matches!(request.get("method").and_then(|m| m.as_str()), Some("stop_func" | "clear_view_plan")) => crate::plan::stop(request, &self.hub),
                (false, [(view, request)], _) if request.get("method").and_then(|m| m.as_str()) == Some("iscope_stop_view") => {
                    self.dispatch.handover().and_then(|c| crate::goto::stop(request, GUIDER, &self.hub).or_else(|| crate::initialize::stop(request, &c.stack, view, &self.hub)))
                }
                (false, [(_, request)], stock) if crate::mosaic::asks_estimate(request).is_some() => crate::mosaic::asks_estimate(request).map(|(scale, angle)| {
                    let exposure = stock.ok().and_then(|s| crate::initialize::stock_call(s, "get_setting", serde_json::json!({}))?["exp_ms"]["stack_l"].as_u64());
                    let hours = crate::mosaic::estimated_hours(scale, angle, exposure);
                    vec![crate::backend::reply_parts(request, &Ok(serde_json::json!({"code": 0, "result": {"estimated_hours": hours}}))).0]
                }),
                (false, [(_, request)], _) if matches!(request.get("method").and_then(|m| m.as_str()), Some("start_solve" | "get_solve_result")) => {
                    self.dispatch.handover().and_then(|c| crate::goto::solve_request(request, &c.view, &c.stack, GUIDER, &self.hub))
                }
                (false, [(_, request)], _) if request.get("method").and_then(|m| m.as_str()) == Some("iscope_match_target_name") => crate::goto::match_target_name(request, &self.hub),
                (false, [(_, request)], _) if matches!(request.get("method").and_then(|m| m.as_str()), Some("start_create_dark" | "start_create_calib_frame")) => {
                    self.dispatch.handover().and_then(|c| crate::initialize::dark_in_view(request, &c.view))
                }
                (false, [(stack, request)], Ok(stock)) if request.get("method").and_then(|m| m.as_str()) == Some("start_create_hpc") => {
                    self.dispatch.handover().and_then(|c| crate::initialize::dark_in_view(request, &c.view).or_else(|| crate::initialize::hot_pixels(request, stack, &job.2, stock, &self.hub)))
                }
                (false, [(_, request)], _) => self.dispatch.handover().and_then(|c| {
                    let method = request.get("method").and_then(|m| m.as_str())?;
                    crate::initialize::for_scenery(method, &c.view).then(|| {
                        crate::backend::answer(job.0, &[(c.view.clone(), request.clone())], &[], self.camera_timeout, &|| self.reason.get().is_some())
                    })
                }),
                _ => None,
            };
            let lines = initialized.unwrap_or_else(|| crate::backend::answer(job.0, &job.1, &job.2, self.camera_timeout, &|| self.reason.get().is_some()));
            // a refused focus has no end to wait for
            if let Some(view) = focus_from {
                let refused = lines.iter().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).any(|r| r["code"].as_i64().is_some_and(|c| c != 0));
                if refused {
                    if let Some(params) = self.hub.take_after_focus() {
                        crate::events::restart_view(view, self.hub.clone(), params);
                    }
                }
            }
            if !self.run(lines.into_iter().map(Act::Deliver).collect()) {
                return;
            }
        }
    }

    /// The `freestar-system` side: its lines go to the session as stock lines do. Losing it never closes the client.
    fn read_system(self: &Arc<Self>, sock: TcpStream) {
        let mut r = BufReader::new(sock);
        let mut line = Vec::new();
        loop {
            match read_line(&mut r, &mut line) {
                Ok(true) => {
                    let text = String::from_utf8_lossy(&line);
                    if !self.run(self.dispatch.system_line(text.trim_end_matches(['\r', '\n']))) {
                        break;
                    }
                }
                Ok(false) => {
                    self.run(self.dispatch.system_lost("closed"));
                    break;
                }
                Err(e) => {
                    self.run(self.dispatch.system_lost(&format!("read: {e}")));
                    break;
                }
            }
        }
    }

    /// Runs `f` on the session and writes its `ToClient` lines under the lock; returns the `ToUpstream` lines, or
    /// None once the connection is closing.
    fn step(&self, f: impl FnOnce(&mut ClientSession) -> Vec<Out>) -> Option<Vec<String>> {
        let mut guard = self.session.lock().unwrap_or_else(|e| e.into_inner());
        let (session, writer) = &mut *guard;
        let mut up = Vec::new();
        for out in f(session) {
            match out {
                Out::ToClient(line) => {
                    if let Err(e) = write_line(writer, &line) {
                        self.close(format!("client write failed: {e}"));
                        return None;
                    }
                }
                Out::ToUpstream(line) => up.push(line),
                Out::Close(why) => {
                    self.close(why);
                    return None;
                }
            }
        }
        Some(up)
    }
}

fn write_line(w: &mut TcpStream, line: &str) -> io::Result<()> {
    let mut buf = Vec::with_capacity(line.len() + 2);
    buf.extend_from_slice(line.as_bytes());
    buf.extend_from_slice(b"\r\n");
    w.write_all(&buf)
}

/// One client from accept to close; returns the close reason.
fn relay(client: TcpStream, ctx: &Ctx, peer: &str, key: Arc<RsaPublicKey>) -> String {
    let up = match TcpStream::connect_timeout(&ctx.upstream, UPSTREAM_CONNECT) {
        Ok(u) => u,
        Err(e) => {
            let _ = client.shutdown(Shutdown::Both);
            return format!("imager unreachable: {e}");
        }
    };
    let clones = (|| Ok::<_, io::Error>((client.try_clone()?, client.try_clone()?, up.try_clone()?, up.try_clone()?)))();
    let Ok((client_r, client_w, up_r, up_w)) = clones else {
        let _ = client.shutdown(Shutdown::Both);
        let _ = up.shutdown(Shutdown::Both);
        return "cannot clone sockets".to_owned();
    };
    for s in [&client, &up] {
        let _ = s.set_nodelay(true);
        let _ = s.set_write_timeout(Some(WRITE_STALL));
    }
    let shared = Arc::new(Shared {
        session: Mutex::new((ClientSession::new(key), client_w)),
        reason: OnceLock::new(),
        client,
        upstream: up,
        dispatch: Dispatch::new(up_w, ctx.routes.clone(), ctx.system, peer.to_owned(), ctx.write_through).with_camera(ctx.camera.clone()),
        threads: Mutex::new(Vec::new()),
        camera_q: Mutex::new(Default::default()),
        camera_cv: std::sync::Condvar::new(),
        camera_worker: std::sync::atomic::AtomicBool::new(false),
        camera_timeout: ctx.camera_timeout,
        hub: ctx.hub.clone(),
        recorder: ctx.recorder.clone(),
        dither_speed_per_pixel: ctx.dither_speed_per_pixel,
        ra_wobble_period_s: ctx.ra_wobble_period_s,
        client_no: CLIENTS.fetch_add(1, Ordering::Relaxed) as u64,
        roster: ctx.roster.clone(),
        metrics: ctx.metrics.clone().map(|r| (r, ctx.routes.clone())),
    });

    let listener: Arc<dyn Listener> = shared.clone();
    ctx.hub.add(Arc::downgrade(&listener));
    // listed, and given a role, only once it has verified: anyone can open the port
    let mut unlisted = Some(Arc::downgrade(&listener));
    let from = shared.client.peer_addr().map(|a| a.ip());
    drop(listener);
    if from.is_err() {
        shared.close("no peer address");
    }

    let sh = shared.clone();
    let upstream_reader = std::thread::Builder::new().name("front-upstream".into()).spawn(move || {
        let mut r = BufReader::new(up_r);
        let mut line = Vec::new();
        loop {
            match read_line(&mut r, &mut line) {
                Ok(true) => {
                    let text = String::from_utf8_lossy(&line);
                    let open = match sh.dispatch.stock_line(text.trim_end_matches(['\r', '\n'])) {
                        Some(acts) => sh.run(acts),
                        None => {
                            // while the camera hand-over is on, the stack and view members of stock's view state are the daemons', and stock's
                            // get_setting gets the camera ranges it lacks without a camera
                            let merged = sh.dispatch.handover().and_then(|c| {
                                crate::backend::merged_view_state_line(&text, &c.stack, &c.view).or_else(|| crate::backend::fill_camera_settings_line(&text))
                            });
                            let text = merged.as_deref().unwrap_or(&text);
                            // stock has no focuser to report while the hand-over is on
                            let focused = sh.dispatch.handover().and_then(|c| crate::backend::focuser_line(text, &c.optics));
                            let text = focused.as_deref().unwrap_or(text);
                            let lp = sh.dispatch.handover().and_then(|c| crate::backend::lp_line(text, &c.optics));
                            let text = lp.as_deref().unwrap_or(text);
                            let alpaca = sh.dispatch.handover().and_then(|c| crate::backend::alpaca_line(text, &c.alpaca));
                            let text = alpaca.as_deref().unwrap_or(text);
                            let usb = sh.dispatch.handover().and_then(|c| crate::backend::usb_line(text, &c.usb));
                            let text = usb.as_deref().unwrap_or(text);
                            // stock's mount mode is not the guider's after a switch it did not see; a short wait, this thread carries every reply
                            let moded = sh.dispatch.handover().and_then(|_| crate::backend::mount_mode_line(text, || crate::mount::Mount(GUIDER.0, Duration::from_secs(1)).mode()));
                            sh.to_client(moded.as_deref().unwrap_or(text)).is_some()
                        }
                    };
                    if !open {
                        break;
                    }
                }
                Ok(false) => break sh.close("imager closed"),
                Err(e) => break sh.close(format!("imager read: {e}")),
            }
        }
    });
    if upstream_reader.is_err() {
        shared.close("no thread for the imager side");
    }

    // the client side, on this thread. The read timeout bounds each wait for bytes, so any received bytes renew it
    // (R40), whether or not they complete a line, and a silent client is closed in every state (R41).
    if let Err(e) = shared.client.set_read_timeout(Some(ctx.idle)) {
        shared.close(format!("cannot set the idle timeout: {e}"));
    }
    let mut r = BufReader::new(client_r);
    let mut line = Vec::new();
    loop {
        match read_line(&mut r, &mut line) {
            Ok(true) => {
                let text = String::from_utf8_lossy(&line);
                // upstream writes happen outside the session lock (dispatch orders them under its own), so a stalled
                // imager cannot hold up lines sealed toward the client
                let Some(up) = shared.step(|s| s.from_client(&text)) else { break };
                if let Ok(ip) = &from {
                    if shared.session.lock().unwrap_or_else(|e| e.into_inner()).0.verified() {
                        if let Some(peer) = unlisted.take() {
                            shared.roster.join(shared.client_no, *ip, peer);
                        }
                    }
                }
                if let Some(r) = &shared.recorder {
                    for l in &up {
                        r.record(shared.client_no, true, l);
                    }
                }
                if !up.iter().all(|l| {
                    // before anything acts on it: a guest's stop must not interrupt the master's plan
                    let forward;
                    let l = match shared.roster.request(shared.client_no, l) {
                        Verdict::Pass => l,
                        Verdict::Forward(rest) => {
                            forward = rest;
                            &forward
                        }
                        Verdict::Reply(line) => return shared.to_client(&line).is_some(),
                    };
                    crate::plan::interrupted(&shared.hub, l);
                    crate::goto::interrupted(&shared.hub, GUIDER, l);
                    shared.run(shared.dispatch.request(l))
                }) {
                    break;
                }
            }
            Ok(false) => break shared.close("client closed"),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                break shared.close("idle: no bytes received")
            }
            Err(e) => break shared.close(format!("client read: {e}")),
        }
    }
    ctx.roster.leave(shared.client_no);
    if let Ok(t) = upstream_reader {
        let _ = t.join();
    }
    let threads = std::mem::take(&mut *shared.threads.lock().unwrap_or_else(|e| e.into_inner()));
    for t in threads {
        let _ = t.join();
    }
    shared.reason.get().cloned().unwrap_or_default()
}

/// Reads one line into `line` (its CRLF kept; the session strips it). Ok(false) at EOF, a partial line discarded. A
/// line longer than `MAX_LINE` plus CRLF is an `InvalidData` error; the socket's read timeout running out with no
/// bytes is a `WouldBlock` or `TimedOut` error.
fn read_line(r: &mut BufReader<TcpStream>, line: &mut Vec<u8>) -> io::Result<bool> {
    line.clear();
    loop {
        let buf = match r.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if buf.is_empty() {
            return Ok(false);
        }
        let (take, done) = match buf.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (buf.len(), false),
        };
        line.extend_from_slice(&buf[..take]);
        r.consume(take);
        // a line may hold MAX_LINE bytes and CRLF; without its newline, at most MAX_LINE bytes and CR
        if line.len() > MAX_LINE + if done { 2 } else { 1 } {
            return Err(io::Error::new(ErrorKind::InvalidData, "line too long"));
        }
        if done {
            return Ok(true);
        }
    }
}
