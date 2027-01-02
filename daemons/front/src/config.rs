// SPDX-License-Identifier: GPL-3.0-or-later
//! `/home/pi/freestar/front.json`: the port the front listens on, the imager it relays to, the PEM public key the
//! signed handshake checks clients against, the client cap, and where stage 1 methods are routed (`system`,
//! `classification`, `to_stock`).
use serde_json::{json, Value};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

/// `scope_fine_move` speed units (15 arcsec each with `dur_sec` 1) per pixel of the S50 (2.39 arcsec); 0 in front.json turns dither off.
const DITHER_SPEED_PER_PIXEL: f64 = 0.15;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Always `FRONT_PORT` when read from the file; kept so tests can serve on an ephemeral port.
    pub listen_port: u16,
    pub upstream: SocketAddr,
    /// A PEM file holding the RSA public key clients are verified against (`public_key`). Without one the front
    /// refuses to start (fail closed).
    pub public_key: Option<String>,
    pub max_clients: usize,
    /// `freestar-system`, which answers the methods the classification gives it.
    pub system: SocketAddr,
    /// The method classification (`daemons/system/classification.json`, installed).
    pub classification: PathBuf,
    /// Methods (`"name"`) and groups (`"group:<name>"`) sent to the stock imager whatever the classification says.
    pub to_stock: Vec<String>,
    /// The camera hand-over: the route file naming the methods the stack and view daemons answer, their Unix control sockets, and the
    /// flag file whose existence turns the hand-over on (`freestar-handover`). Off by default.
    pub stack_routes: PathBuf,
    pub stack: PathBuf,
    pub view: PathBuf,
    pub optics: PathBuf,
    pub alpaca: PathBuf,
    pub usb: PathBuf,
    pub handover_flag: PathBuf,
    /// Debug only: while this file exists when the front starts, the decrypted session is recorded (bodies included) under `record_dir`.
    pub record_flag: PathBuf,
    pub record_dir: PathBuf,
    /// Exists while guest mode is on (`guest.rs`), so it is kept across restarts.
    pub guest_flag: PathBuf,
    /// The master's address while guest mode is on, for `guest-fence.sh`.
    pub guest_fence: PathBuf,
    /// How a dither step in pixels becomes the speed of `scope_fine_move` (see `dither.rs`). 0 never moves the mount.
    pub dither_speed_per_pixel: f64,
    /// The period of the mount's RA wobble (`wobble.rs`), to be corrected during a stack in EQ mode; 0 leaves the mount alone. An S50: 598.36.
    pub ra_wobble_period_s: f64,
    /// The app's `stack_dither` setting as Freestar sends it to stock at each start (stock forgets it across a restart).
    /// `None` (`null` in front.json) leaves stock's own.
    pub stack_dither: Option<Value>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            listen_port: FRONT_PORT,
            upstream: SocketAddr::from((Ipv4Addr::LOCALHOST, 4700)),
            public_key: None,
            max_clients: 2,
            system: SocketAddr::from((Ipv4Addr::LOCALHOST, SYSTEM_PORT)),
            classification: PathBuf::from(CLASSIFICATION),
            to_stock: Vec::new(),
            stack_routes: PathBuf::from(STACK_ROUTES),
            stack: PathBuf::from(STACK_SOCKET),
            view: PathBuf::from(VIEW_SOCKET),
            optics: PathBuf::from(OPTICS_SOCKET),
            alpaca: PathBuf::from(ALPACA_SOCKET),
            usb: PathBuf::from(USB_SOCKET),
            handover_flag: PathBuf::from(HANDOVER_FLAG),
            record_flag: PathBuf::from(RECORD_FLAG),
            record_dir: PathBuf::from(RECORD_DIR),
            guest_flag: PathBuf::from(GUEST_FLAG),
            guest_fence: PathBuf::from("/run/freestar-front/guest-allow"),
            dither_speed_per_pixel: DITHER_SPEED_PER_PIXEL,
            ra_wobble_period_s: 0.0,
            stack_dither: Some(json!({"pix": 50, "interval": 10, "enable": true})),
        }
    }
}

/// The port the front listens on: the target of the 4700 redirect, which is fixed in `front-redirect.sh`.
pub const FRONT_PORT: u16 = 4705;

/// The port `freestar-system` listens on, on loopback.
pub const SYSTEM_PORT: u16 = 4706;

/// Where the build installs the classification.
pub const CLASSIFICATION: &str = "/usr/share/freestar/system-classification.json";

/// The camera hand-over's installed route file, the daemons' control sockets, and the flag that turns it on.
pub const STACK_ROUTES: &str = "/usr/share/freestar/stack-routes.json";
pub const STACK_SOCKET: &str = "/run/freestar/stack.sock";
pub const VIEW_SOCKET: &str = "/run/freestar/view.sock";
pub const OPTICS_SOCKET: &str = "/run/freestar/optics.sock";
pub const ALPACA_SOCKET: &str = "/run/freestar-alpaca/alpaca.sock";

/// Where `freestar-usbnet` answers.
const USB_SOCKET: &str = "/run/freestar-usbnet/control.sock";
pub const HANDOVER_FLAG: &str = "/home/pi/freestar/camera-handover";

/// The debug recording of the session: its flag file and its directory (`handover.sh record`).
/// Where guest mode is kept.
pub const GUEST_FLAG: &str = "/home/pi/freestar/guest-mode";
pub const RECORD_FLAG: &str = "/run/freestar/record-session";
pub const RECORD_DIR: &str = "/home/pi/freestar/recordings";

/// The most clients the front will serve at once, whatever the file says.
pub const MAX_CLIENTS_LIMIT: usize = 8;

/// A missing file is the default. An unreadable file, bad JSON or an invalid member keeps the default for that
/// member, with one log line per process (a typo must not stop the front).
pub fn read(path: &Path) -> Config {
    let mut c = Config::default();
    let Ok(text) = std::fs::read_to_string(path) else { return c };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        crate::warn_once("config", "front.json is not valid JSON; using the defaults");
        return c;
    };
    // the redirect (front-redirect.sh) always targets 4705, so any other port would leave outside 4700 unanswered
    if v.get("listen_port").is_some_and(|p| p.as_u64() != Some(FRONT_PORT.into())) {
        crate::warn_once("config-port", "front.json \"listen_port\" must be 4705, the port the redirect targets; using 4705");
    }
    match v.get("upstream").and_then(|u| u.as_str()).and_then(|u| u.parse::<SocketAddr>().ok()) {
        Some(u) => c.upstream = u,
        None if v.get("upstream").is_some() => crate::warn_once("config-upstream", "front.json \"upstream\" must be an ip:port; using 127.0.0.1:4700"),
        None => {}
    }
    match v.get("public_key") {
        Some(Value::String(p)) if p.starts_with('/') => c.public_key = Some(p.clone()),
        Some(_) => crate::warn_once("config-key", "front.json \"public_key\" must be an absolute path to a PEM file; no key is loaded"),
        None => {}
    }
    match v.get("max_clients").and_then(|m| m.as_u64()).filter(|m| (1..=MAX_CLIENTS_LIMIT as u64).contains(m)) {
        Some(m) => c.max_clients = m as usize,
        None if v.get("max_clients").is_some() => crate::warn_once("config-clients", "front.json \"max_clients\" must be 1 to 8; using 2"),
        None => {}
    }
    match v.get("system").and_then(|u| u.as_str()).and_then(|u| u.parse::<SocketAddr>().ok()) {
        Some(u) => c.system = u,
        None if v.get("system").is_some() => crate::warn_once("config-system", "front.json \"system\" must be an ip:port; using 127.0.0.1:4706"),
        None => {}
    }
    match v.get("classification") {
        Some(Value::String(p)) if p.starts_with('/') => c.classification = PathBuf::from(p),
        Some(_) => crate::warn_once("config-classification", &format!("front.json \"classification\" must be an absolute path; using {CLASSIFICATION}")),
        None => {}
    }
    match v.get("to_stock") {
        Some(Value::Array(a)) if a.iter().all(Value::is_string) => {
            c.to_stock = a.iter().filter_map(Value::as_str).map(str::to_owned).collect();
        }
        Some(_) => crate::warn_once("config-to-stock", "front.json \"to_stock\" must be an array of method or \"group:<name>\" strings; ignored"),
        None => {}
    }
    for (key, slot) in [
        ("stack_routes", &mut c.stack_routes),
        ("stack", &mut c.stack),
        ("view", &mut c.view),
        ("optics", &mut c.optics),
        ("alpaca", &mut c.alpaca),
        ("usb", &mut c.usb),
        ("handover_flag", &mut c.handover_flag),
        ("record_flag", &mut c.record_flag),
        ("record_dir", &mut c.record_dir),
    ] {
        match v.get(key) {
            Some(Value::String(p)) if p.starts_with('/') => *slot = PathBuf::from(p),
            Some(_) => crate::warn_once(&format!("config-{key}"), &format!("front.json \"{key}\" must be an absolute path; using the default")),
            None => {}
        }
    }
    match v.get("dither_speed_per_pixel").map(|d| d.as_f64().filter(|d| d.is_finite() && *d >= 0.0)) {
        Some(Some(d)) => c.dither_speed_per_pixel = d,
        Some(None) => crate::warn_once("config-dither", "front.json \"dither_speed_per_pixel\" must be a number, 0 or more; the default is used"),
        None => {}
    }
    // a gear wave takes minutes; anything shorter is a typing error that would have the mount chasing noise
    match v.get("ra_wobble_period_s").map(|d| d.as_f64().filter(|d| *d == 0.0 || (120.0..=3600.0).contains(d))) {
        Some(Some(d)) => c.ra_wobble_period_s = d,
        Some(None) => crate::warn_once("config-wobble", "front.json \"ra_wobble_period_s\" must be 0 or 120 to 3600 seconds; the default is used"),
        None => {}
    }
    match v.get("stack_dither") {
        Some(Value::Null) => c.stack_dither = None,
        Some(d) if d["pix"].as_f64().is_some_and(|p| p > 0.0) && d["interval"].as_u64().is_some_and(|i| i > 0) && d["enable"].is_boolean() => {
            c.stack_dither = Some(json!({"pix": d["pix"], "interval": d["interval"], "enable": d["enable"]}));
        }
        Some(_) => crate::warn_once("config-stack-dither", "front.json \"stack_dither\" must be {\"pix\",\"interval\",\"enable\"} or null; the default is used"),
        None => {}
    }
    c
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
