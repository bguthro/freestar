// SPDX-License-Identifier: GPL-3.0-or-later
//! The filter wheel (ASCOM `IFilterWheelV2`), turned by `freestar-opticsd`.
use crate::alpaca::Reply;
use crate::common::{error, integer, Common, No};
use crate::daemon::call;
use crate::http::Request;
use crate::server::Device;
use serde_json::{json, Value};
use std::path::PathBuf;

/// The slots, by the wheel's own numbers.
const NAMES: [&str; 3] = ["Dark", "IR cut", "Light pollution"];

pub struct Wheel {
    socket: PathBuf,
    common: Common,
}

impl Wheel {
    pub fn new(socket: PathBuf) -> Wheel {
        Wheel { socket, common: Common::new("filter wheel", 2) }
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, No> {
        Ok(call(&self.socket, method, params)?)
    }
}

impl Device for Wheel {
    fn kind(&self) -> (&'static str, &'static str) {
        ("filterwheel", "FilterWheel")
    }

    fn handle(&self, member: &str, req: &Request) -> Result<Reply, u16> {
        let probe = || self.call("get_wheel_position", json!({})).map(drop);
        self.common.handle(member, req, probe, || {}, |get| {
            Ok(match (member, get) {
                ("names", true) => json!(NAMES),
                ("focusoffsets", true) => json!([0, 0, 0]),
                // -1 while it turns, which is ASCOM's answer too
                ("position", true) => self.call("get_wheel_position", json!({}))?,
                ("position", false) => {
                    let slot = integer(req, "Position")?;
                    if !(0..NAMES.len() as i64).contains(&slot) {
                        return error(crate::alpaca::INVALID_VALUE, "no such filter");
                    }
                    self.call("set_wheel_position", json!([slot]))?;
                    Value::Null
                }
                _ => return Err(No::Http),
            })
        })
    }

    fn stop_motion(&self) {}
}
