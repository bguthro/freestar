// SPDX-License-Identifier: GPL-3.0-or-later
//! The focuser (ASCOM `IFocuserV3`), moved by `freestar-opticsd`.
use crate::alpaca::Reply;
use crate::common::{error, integer, not_implemented, Common, No};
use crate::daemon::call;
use crate::http::Request;
use crate::server::Device;
use serde_json::{json, Value};
use std::path::PathBuf;

/// The travel, as `freestar-opticsd` has it.
const MAX: i64 = 2600;

pub struct Focuser {
    socket: PathBuf,
    common: Common,
}

impl Focuser {
    pub fn new(socket: PathBuf) -> Focuser {
        Focuser { socket, common: Common::new("focuser", 3) }
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, No> {
        Ok(call(&self.socket, method, params)?)
    }
}

impl Device for Focuser {
    fn kind(&self) -> (&'static str, &'static str) {
        ("focuser", "Focuser")
    }

    fn handle(&self, member: &str, req: &Request) -> Result<Reply, u16> {
        let probe = || self.call("get_focuser_position", json!({})).map(drop);
        self.common.handle(member, req, probe, || {}, |get| {
            Ok(match (member, get) {
                ("absolute", true) => json!(true),
                ("position", true) => self.call("get_focuser_position", json!({}))?,
                ("ismoving", true) => json!(self.call("get_focuser_state", json!({}))?["state"] != "idle"),
                ("maxstep" | "maxincrement", true) => json!(MAX),
                ("tempcomp" | "tempcompavailable", true) => json!(false),
                ("stepsize" | "temperature", true) | ("tempcomp", false) => return not_implemented(),
                ("move", false) => {
                    let to = integer(req, "Position")?;
                    if !(0..=MAX).contains(&to) {
                        return error(crate::alpaca::INVALID_VALUE, "Position is out of range");
                    }
                    self.call("move_focuser", json!({"step": to, "ret_step": true}))?;
                    Value::Null
                }
                ("halt", false) => {
                    self.call("stop_focuser", json!({}))?;
                    Value::Null
                }
                _ => return Err(No::Http),
            })
        })
    }

    // a move takes under 5 s and ends by itself
    fn stop_motion(&self) {}
}
