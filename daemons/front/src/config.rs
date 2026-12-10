// SPDX-License-Identifier: GPL-3.0-or-later
//! `/home/pi/freestar/front.json`: the port the front listens on, the imager it relays to, the PEM public key the
//! signed handshake checks clients against, and the client cap.
use serde_json::Value;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Always `FRONT_PORT` when read from the file; kept so tests can serve on an ephemeral port.
    pub listen_port: u16,
    pub upstream: SocketAddr,
    /// A PEM file holding the RSA public key clients are verified against (`public_key`). Without one the front
    /// refuses to start (fail closed).
    pub public_key: Option<String>,
    pub max_clients: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config { listen_port: FRONT_PORT, upstream: SocketAddr::from((Ipv4Addr::LOCALHOST, 4700)), public_key: None, max_clients: 2 }
    }
}

/// The port the front listens on: the target of the 4700 redirect, which is fixed in `front-redirect.sh`.
pub const FRONT_PORT: u16 = 4705;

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
    c
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
