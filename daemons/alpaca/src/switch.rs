// SPDX-License-Identifier: GPL-3.0-or-later
//! The dew heater as one ASCOM `ISwitchV2` switch, 0 to 100 percent. The stock imager still drives its output under the hand-over,
//! so it is asked on its loopback port, and the app's own heater control shows the same state.
use crate::alpaca::{Reply, INVALID_VALUE};
use crate::common::{boolean, error, float, integer, not_implemented, Common, No};
use crate::guider::Guider;
use crate::http::Request;
use crate::server::Device;
use serde_json::{json, Value};
use std::net::SocketAddr;

pub struct Switch {
    stock: Guider,
    common: Common,
}

impl Switch {
    pub fn new(stock: SocketAddr) -> Switch {
        Switch { stock: Guider::imager(stock), common: Common::new("switch", 2) }
    }

    fn power(&self) -> Result<i64, No> {
        let heater = self.stock.call("pi_output_get2", json!("heater"))?;
        // off, stock reports 100: only an on heater has a power
        Ok(if heater["state"] == true { heater["value"].as_f64().unwrap_or(0.0).round() as i64 } else { 0 })
    }

    fn set(&self, power: i64) -> Result<Value, No> {
        let heater = json!({"state": power > 0, "value": if power > 0 { power } else { 90 }});
        self.stock.call("pi_output_set2", json!({"heater": heater}))?;
        Ok(Value::Null)
    }
}

impl Device for Switch {
    fn kind(&self) -> (&'static str, &'static str) {
        ("switch", "Switch")
    }

    fn handle(&self, member: &str, req: &Request) -> Result<Reply, u16> {
        let probe = || self.power().map(drop);
        self.common.handle(member, req, probe, || {}, |get| {
            if member == "maxswitch" && get {
                return Ok(json!(1));
            }
            if integer(req, "Id")? != 0 {
                return error(INVALID_VALUE, "no such switch");
            }
            Ok(match (member, get) {
                ("canwrite", true) => json!(true),
                ("getswitch", true) => json!(self.power()? > 0),
                ("getswitchvalue", true) => json!(self.power()?),
                ("getswitchname", true) => json!("Dew heater"),
                ("getswitchdescription", true) => json!("Lens dew heater power, percent"),
                ("minswitchvalue", true) => json!(0),
                ("maxswitchvalue", true) => json!(100),
                ("switchstep", true) => json!(1),
                ("setswitch", false) => self.set(if boolean(req, "State")? { 100 } else { 0 })?,
                ("setswitchvalue", false) => {
                    let v = float(req, "Value")?;
                    if !(0.0..=100.0).contains(&v) {
                        return error(INVALID_VALUE, "Value is out of range");
                    }
                    self.set(v.round() as i64)?
                }
                ("setswitchname", false) => return not_implemented(),
                _ => return Err(No::Http),
            })
        })
    }

    // the heater moves nothing; the app may want it left on
    fn stop_motion(&self) {}
}
