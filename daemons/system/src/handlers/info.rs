// SPDX-License-Identifier: GPL-3.0-or-later
//! The `info` group: `test_connection`, `test`, `need_reboot`, `get_power_supply`. Each ignores `params`.
use crate::server::{Ctx, Handler, Reply};
use serde_json::Value;
use std::path::PathBuf;

/// `test_connection`: the fixed string `server connected!`.
pub struct TestConnection;

impl Handler for TestConnection {
    fn call(&self, _: &str, _: Option<&Value>, _: &Ctx) -> Reply {
        Reply::Ok(Value::from("server connected!"))
    }
}

/// `test`: always the integer 0 (stock loads a file and discards it; Freestar need not).
pub struct Test;

impl Handler for Test {
    fn call(&self, _: &str, _: Option<&Value>, _: &Ctx) -> Reply {
        Reply::Ok(Value::from(0))
    }
}

/// `need_reboot`: true while the marker path exists (stock tests it with `access`).
pub struct NeedReboot {
    pub marker: PathBuf,
}

impl Handler for NeedReboot {
    fn call(&self, _: &str, _: Option<&Value>, _: &Ctx) -> Reply {
        Reply::Ok(Value::from(self.marker.exists()))
    }
}

/// `get_power_supply`: always 210 `not supported`, as stock answers it.
pub struct GetPowerSupply;

impl Handler for GetPowerSupply {
    fn call(&self, _: &str, _: Option<&Value>, _: &Ctx) -> Reply {
        Reply::Err { code: 210, error: "not supported".into() }
    }
}
