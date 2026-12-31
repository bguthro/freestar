// SPDX-License-Identifier: GPL-3.0-or-later
//! What every device answers: the parameters, the common members and who is connected.
use crate::alpaca::{Error, Reply, INVALID_VALUE, NOT_CONNECTED, NOT_IMPLEMENTED};
use crate::http::Request;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Mutex;

pub const VALUE_NOT_SET: u32 = 0x402;
const ACTION_NOT_IMPLEMENTED: u32 = 0x40C;

/// Why a request is not answered with a value: an Alpaca error, or a request that cannot be read (HTTP 400).
pub enum No {
    Alpaca(Error),
    Http,
}

impl From<Error> for No {
    fn from(e: Error) -> No {
        No::Alpaca(e)
    }
}

pub fn error<T>(number: u32, text: &str) -> Result<T, No> {
    Err(No::Alpaca(Error(number, text.into())))
}

pub fn text<'a>(req: &'a Request, name: &str) -> Result<&'a str, No> {
    req.param(name).ok_or(No::Http)
}

pub fn float(req: &Request, name: &str) -> Result<f64, No> {
    text(req, name)?.trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or(No::Http)
}

pub fn integer(req: &Request, name: &str) -> Result<i64, No> {
    text(req, name)?.trim().parse().map_err(|_| No::Http)
}

pub fn boolean(req: &Request, name: &str) -> Result<bool, No> {
    match text(req, name)?.trim().to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(No::Http),
    }
}

pub fn within(v: f64, lo: f64, hi: f64, what: &str) -> Result<f64, No> {
    if (lo..=hi).contains(&v) {
        Ok(v)
    } else {
        error(INVALID_VALUE, &format!("{what} is out of range"))
    }
}

pub fn client(req: &Request) -> u64 {
    req.param("ClientID").and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

pub fn not_implemented<T>() -> Result<T, No> {
    error(NOT_IMPLEMENTED, "not implemented")
}

pub struct Common {
    name: &'static str,
    interface: u32,
    clients: Mutex<HashSet<u64>>,
}

impl Common {
    pub fn new(name: &'static str, interface: u32) -> Common {
        Common { name, interface, clients: Mutex::default() }
    }

    pub fn connected(&self) -> bool {
        !self.clients.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    /// One request: the common members here, anything else to `member_of` once connected. `probe` says whether what is behind the
    /// device answers; `released` runs when the last client leaves.
    pub fn handle(
        &self,
        member: &str,
        req: &Request,
        probe: impl FnOnce() -> Result<(), No>,
        released: impl FnOnce(),
        member_of: impl FnOnce(bool) -> Result<Value, No>,
    ) -> Result<Reply, u16> {
        let answer = || -> Result<Value, No> {
            let get = req.method == "GET";
            if !get && req.method != "PUT" {
                return Err(No::Http);
            }
            let clients = || self.clients.lock().unwrap_or_else(|e| e.into_inner());
            match (member, get) {
                ("connected", true) => return Ok(json!(!clients().is_empty())),
                ("connected", false) => {
                    if boolean(req, "Connected")? {
                        probe()?;
                        clients().insert(client(req));
                    } else {
                        let last = {
                            let mut c = clients();
                            c.remove(&client(req)) && c.is_empty()
                        };
                        if last {
                            released();
                        }
                    }
                    return Ok(Value::Null);
                }
                ("name", true) => return Ok(json!(format!("Seestar S50 {}", self.name))),
                ("description", true) => return Ok(json!(format!("Seestar S50 {}, Freestar", self.name))),
                ("driverinfo", true) => return Ok(json!("freestar-alpaca")),
                ("driverversion", true) => return Ok(json!(env!("CARGO_PKG_VERSION"))),
                ("interfaceversion", true) => return Ok(json!(self.interface)),
                ("supportedactions", true) => return Ok(json!([])),
                ("action", false) => return error(ACTION_NOT_IMPLEMENTED, "no actions"),
                ("commandblind" | "commandbool" | "commandstring", false) => return not_implemented(),
                _ => {}
            }
            if clients().is_empty() {
                return error(NOT_CONNECTED, "not connected");
            }
            member_of(get)
        };
        reply(answer())
    }
}

pub fn reply(answer: Result<Value, No>) -> Result<Reply, u16> {
    match answer {
        Ok(v) => Ok(Ok(v)),
        Err(No::Alpaca(e)) => Ok(Err(e)),
        Err(No::Http) => Err(400),
    }
}
