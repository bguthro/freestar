// SPDX-License-Identifier: GPL-3.0-or-later
//! The `settings` group's write-through: `set_setting` for its owned members (the classification's `owned_members`,
//! `lang` and `beep_volume`). The front sends a request here only after stock replied 0 to it, and only when every
//! `params` member is owned, so stock has already applied the change and emitted the `Setting` event. This handler
//! keeps the values in `State` under `set_setting` (merged with what is there, as received) and replies as stock did,
//! result int 0. It sends no event: a second `Setting` would reach the client twice.
//!
//! A request the front should never send (front bug) is refused and nothing is stored: an unowned member gets 105,
//! params that are not a non-empty member object get 102, each with the classification's text for that code.
//! Logs the method, member names and codes only, never values.
use crate::server::{Ctx, Handler, Reply};
use serde_json::Value;

const METHOD: &str = "set_setting";

/// `set_setting`, owning `owned`.
pub struct SetSetting {
    pub owned: Vec<String>,
}

impl Handler for SetSetting {
    fn call(&self, _: &str, params: Option<&Value>, ctx: &Ctx) -> Reply {
        let Some(members) = params.and_then(Value::as_object).filter(|m| !m.is_empty()) else {
            crate::warn_once("set_setting-params", "set_setting arrived without a member object; refused 102, nothing stored (logged once)");
            return Reply::Err { code: 102, error: "invalid params".into() };
        };
        if let Some(bad) = members.keys().find(|k| !self.owned.contains(k)) {
            crate::warn_once("set_setting-unowned", &format!("set_setting arrived with unowned member {bad}; refused 105, nothing stored (logged once)"));
            return Reply::Err { code: 105, error: "expected string param".into() };
        }
        // one lock across merge and save: saves share one temp file name
        let mut state = ctx.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut merged = state.get(METHOD).and_then(Value::as_object).cloned().unwrap_or_default();
        merged.extend(members.iter().map(|(k, v)| (k.clone(), v.clone())));
        state.set(METHOD, Value::Object(merged));
        if let Err(e) = state.save() {
            // stock holds the value and the next start re-seeds from it; the client's write did succeed
            crate::warn_once("set_setting-save", &format!("cannot save {} after set_setting ({e}); kept in memory, replied 0 (logged once)", state.path().display()));
        }
        Reply::Ok(Value::from(0))
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
