// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a decrypted request goes: the stock imager, `freestar-system`, or both in turn (write-through), by the method
//! classification (`daemons/system/classification.json`) and `front.json`'s `to_stock`. Anything not plainly Freestar's
//! goes to stock: unknown methods, the handshake's `front` methods, mixed batches, and a write-through with any member
//! Freestar does not own. The exception is `refuse`: a request (or batch) naming a refuse method is never sent to stock
//! on any path; whenever it would be, the front answers it itself (`refusal`). `to_stock` does not lift a refusal. With
//! no usable classification there is no refuse list, and everything goes to stock as in stage 0. Nothing here logs
//! request contents.
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Which camera-side daemon answers a method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Stack,
    View,
    Optics,
    /// `freestar-alpaca`: only the app's "Seestar Alpaca" switch, not a name the route file takes.
    Alpaca,
    /// `freestar-usbnet`: only the app's "Interface mode" switch, likewise.
    Usb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The stock imager, as in stage 0.
    Stock,
    /// `freestar-system` answers (an `answer` or `refuse` method).
    System,
    /// A Freestar daemon answers (camera hand-over only): the stack daemon or the view daemon.
    Stack(Backend),
    /// The stock imager first; on its code 0, `freestar-system`, whose reply the client gets.
    WriteThrough,
}

/// The classification version this front understands; any other routes everything to stock.
pub const VERSION: u64 = 1;

enum Rule {
    System,
    /// Write-through when every member of `params` is one of these.
    WriteThrough(HashSet<String>),
}

/// Members that always leave a request with stock: guest mode and the master and client identity (deferred).
fn never_owned(member: &str) -> bool {
    member == "guest_mode" || member == "master_cli" || member.starts_with("cli_")
}

/// The method table. Empty (everything to stock) if the classification could not be used.
pub struct Routes {
    rules: HashMap<String, Rule>,
    /// Each `refuse` method's stock refusal: the entry's first non-zero `reply.codes` and its `reply.errors` text.
    refusals: HashMap<String, (i64, String)>,
    /// The top-level `errors["103"]`: what the other elements of a refused batch get.
    not_found: (i64, String),
    /// The methods the camera daemons answer while the hand-over is on (`stack-routes.json`); empty without a usable file.
    stack: HashMap<String, Backend>,
    /// Every method the classification names, whatever its disposition.
    names: HashSet<String>,
}

struct Table {
    names: HashSet<String>,
    rules: HashMap<String, Rule>,
    refusals: HashMap<String, (i64, String)>,
    not_found: (i64, String),
}

impl Routes {
    /// Reads the classification and applies `to_stock` (method names, or `group:<name>`). A missing or malformed file,
    /// or one whose `version` is not 1, gives a table that sends everything to stock, with one warning.
    pub fn load(path: &Path, to_stock: &[String]) -> Routes {
        let parsed = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))
            .and_then(|t| parse(&t, to_stock).map_err(|e| format!("{} {e}", path.display())));
        match parsed {
            Ok(Table { rules, refusals, not_found, names }) => Routes { rules, refusals, not_found, stack: HashMap::new(), names },
            Err(e) => {
                crate::warn_once("classification", &format!("classification {e}; routing every method to the stock imager"));
                Routes { rules: HashMap::new(), refusals: HashMap::new(), not_found: (103, String::new()), stack: HashMap::new(), names: HashSet::new() }
            }
        }
    }

    /// Adds the camera hand-over's route file. A missing or malformed file (or one that is not version 1, or names a backend other than
    /// `stack`, `view` or `optics`) adds nothing, with one warning: no method then goes to a daemon.
    pub fn with_stack_routes(mut self, path: &Path) -> Routes {
        let parsed = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))
            .and_then(|t| parse_stack_routes(&t).map_err(|e| format!("{} {e}", path.display())));
        match parsed {
            Ok(m) => self.stack = m,
            Err(e) => crate::warn_once("stack-routes", &format!("stack routes {e}; camera methods stay with the stock imager")),
        }
        self
    }

    /// Whether the classification or the stack routes name this method.
    pub fn knows(&self, method: &str) -> bool {
        self.names.contains(method) || self.stack.contains_key(method)
    }

    /// The target of one request line with the camera hand-over off (an object, or a batch whose elements all share a System target).
    pub fn target(&self, request_text: &str) -> Target {
        self.target_with(request_text, false)
    }

    /// The target of one request line. With `handover` on, a method in the stack route file goes to its daemon (a refuse method never
    /// does), and a batch whose elements all go to a daemon goes to `Stack` (the caller splits it per element); any other mix is left to the caller.
    pub fn target_with(&self, request_text: &str, handover: bool) -> Target {
        let value = serde_json::from_str::<Value>(request_text);
        if handover {
            if let Ok(v) = &value {
                match v {
                    Value::Object(_) => {
                        if let Some(b) = self.stack_backend(v) {
                            return Target::Stack(b);
                        }
                    }
                    Value::Array(a) if !a.is_empty() => {
                        // every element is a camera method (for either daemon): the caller splits the batch by element
                        if let Some(b) = self.stack_backend(&a[0]).filter(|_| a.iter().all(|e| self.stack_backend(e).is_some())) {
                            return Target::Stack(b);
                        }
                    }
                    _ => {}
                }
            }
        }
        if self.rules.is_empty() {
            return Target::Stock;
        }
        match value {
            Ok(Value::Array(a)) if !a.is_empty() && a.iter().all(|e| self.one(e) == Target::System) => Target::System,
            Ok(v @ Value::Object(_)) => self.one(&v),
            _ => Target::Stock,
        }
    }

    /// The daemon that answers this request while the hand-over is on: its method is in the route file and is not a refuse method (and a `set_setting` is one of the view's settings alone).
    pub(crate) fn stack_backend(&self, req: &Value) -> Option<Backend> {
        let method = req.get("method").and_then(Value::as_str)?;
        if self.refusals.contains_key(method) {
            return None;
        }
        // the mosaic time estimate is the front's to answer (net.rs); stock has no camera to work it out with
        if crate::mosaic::asks_estimate(req).is_some() {
            return Some(Backend::View);
        }
        // the light-pollution filter is a wheel position: stock, told of it, would move the wheel itself
        let only = |key: &str| req.get("params").and_then(Value::as_object).is_some_and(|p| p.len() == 1 && p.contains_key(key));
        if method == "set_setting" && only("stack_lenhance") {
            return Some(Backend::Optics);
        }
        // stock, told of it, would start its own Alpaca server
        if method == "set_setting" && only("alpaca_enable") {
            return Some(Backend::Alpaca);
        }
        // the port's role is the kernel's, which stock does not know how to change under Freestar
        if method == "set_setting" && only("typec_mode") {
            return Some(Backend::Usb);
        }
        // of the settings only the view's are the camera's, and each only on its own: anything else is stock's to store
        const VIEW_SETTINGS: [&str; 5] = ["rtsp_roi_index", "ae_bri_percent", "manual_exp", "isp_exp_ms", "isp_gain"];
        if method == "set_setting" && !req.get("params").and_then(Value::as_object).is_some_and(|p| p.len() == 1 && p.keys().all(|k| VIEW_SETTINGS.contains(&k.as_str()))) {
            return None;
        }
        // of the controls only the temperature is read by a daemon: the app sends `{"name": ...}`, others `[name]`
        if method == "get_control_value" && !req.get("params").and_then(|p| p.get("name").or_else(|| p.get(0))).is_some_and(|n| n == "temperature") {
            return None;
        }
        // a view plan is the front's to run, and its stop is the only `stop_func` it takes
        let plan_stop = method == "stop_func" && req.get("params").and_then(|p| p.get("name")).is_some_and(|n| n == "ViewPlan");
        if plan_stop || matches!(method, "set_view_plan" | "clear_view_plan") {
            return Some(Backend::View);
        }
        // a bias or flat run has no stop method of its own: its `stop_func` goes where its start went
        if method == "stop_func" && req.get("params").and_then(|p| p.get("name")).is_some_and(|n| n == "CreateCalibFrame") {
            return self.stack.get("start_create_calib_frame").copied();
        }
        if method == "stop_func" && req.get("params").and_then(|p| p.get("name")).is_some_and(|n| n == "CreateHPC") {
            return self.stack.get("start_create_hpc").copied();
        }
        self.stack.get(method).copied()
    }

    /// The front's own reply to a request that names a refuse method, which must never reach stock: for an object, its
    /// refusal; for a batch with any refuse element, the whole batch answered (refuse elements with their refusal, the
    /// rest with the stock "method not found"), never split. None for anything else, which may go to stock.
    pub fn refusal(&self, request_text: &str) -> Option<String> {
        if self.refusals.is_empty() {
            return None;
        }
        let refused = |e: &Value| e.get("method").and_then(Value::as_str).and_then(|m| self.refusals.get(m));
        match serde_json::from_str::<Value>(request_text).ok()? {
            Value::Array(a) if a.iter().any(|e| refused(e).is_some()) => {
                let parts: Vec<String> = a
                    .iter()
                    .map(|e| {
                        let (code, text) = refused(e).unwrap_or(&self.not_found);
                        let method = e.get("method").and_then(Value::as_str);
                        crate::session::error_body(method, e.get("id").unwrap_or(&Value::Null), *code, text)
                    })
                    .collect();
                Some(format!("[{}]", parts.join(",")))
            }
            v @ Value::Object(_) => {
                let (code, text) = refused(&v)?;
                let method = v.get("method").and_then(Value::as_str);
                Some(crate::session::error_body(method, v.get("id").unwrap_or(&Value::Null), *code, text))
            }
            _ => None,
        }
    }

    /// True if `method` is written through (whatever the members of a given request).
    pub fn writes_through(&self, method: &str) -> bool {
        matches!(self.rules.get(method), Some(Rule::WriteThrough(_)))
    }

    fn one(&self, req: &Value) -> Target {
        let Some(method) = req.get("method").and_then(Value::as_str) else { return Target::Stock };
        match self.rules.get(method) {
            Some(Rule::System) => Target::System,
            Some(Rule::WriteThrough(owned)) => {
                // the stock reply is matched by id, so a write-through needs one
                let has_id = req.get("id").is_some_and(|i| !i.is_null());
                let params = req.get("params").and_then(Value::as_object).filter(|p| !p.is_empty());
                match params {
                    Some(p) if has_id && p.keys().all(|k| owned.contains(k) && !never_owned(k)) => Target::WriteThrough,
                    _ => Target::Stock,
                }
            }
            None => Target::Stock,
        }
    }
}

/// A refuse entry's stock refusal, read as `freestar-system` reads it: the first non-zero `reply.codes` and its text.
fn refusal_of(e: &Value) -> Result<(i64, String), &'static str> {
    let reply = e.get("reply");
    let code = reply
        .and_then(|r| r.get("codes"))
        .and_then(Value::as_array)
        .and_then(|c| c.iter().filter_map(Value::as_i64).find(|c| *c != 0))
        .ok_or("has a refuse entry without a non-zero reply code")?;
    let text = reply
        .and_then(|r| r.get("errors"))
        .and_then(|t| t.get(code.to_string()))
        .and_then(Value::as_str)
        .ok_or("has a refuse entry without the error text for its code")?;
    Ok((code, text.to_owned()))
}

fn parse_stack_routes(text: &str) -> Result<HashMap<String, Backend>, &'static str> {
    let v: Value = serde_json::from_str(text).map_err(|_| "is not valid JSON")?;
    if v.get("version").and_then(Value::as_u64) != Some(1) {
        return Err("is not version 1");
    }
    let routes = v.get("routes").and_then(Value::as_object).ok_or("has no \"routes\" object")?;
    routes
        .iter()
        .map(|(m, b)| match b.as_str() {
            Some("stack") => Ok((m.clone(), Backend::Stack)),
            Some("view") => Ok((m.clone(), Backend::View)),
            Some("optics") => Ok((m.clone(), Backend::Optics)),
            _ => Err("names a backend other than stack, view or optics"),
        })
        .collect()
}

fn parse(text: &str, to_stock: &[String]) -> Result<Table, &'static str> {
    let v: Value = serde_json::from_str(text).map_err(|_| "is not valid JSON")?;
    if v.get("version").and_then(Value::as_u64) != Some(VERSION) {
        return Err("is not version 1");
    }
    let not_found = v
        .get("errors")
        .and_then(|e| e.get("103"))
        .and_then(Value::as_str)
        .ok_or("has no top-level errors[\"103\"] text")?;
    let methods = v.get("methods").and_then(Value::as_object).ok_or("has no \"methods\" object")?;
    let mut rules = HashMap::new();
    let mut refusals = HashMap::new();
    for (name, e) in methods {
        let group = e.get("group").and_then(Value::as_str).ok_or("has an entry without a group")?;
        let rule = match e.get("disposition").and_then(Value::as_str) {
            Some("answer") => Some(Rule::System),
            Some("refuse") => {
                // kept whatever to_stock says: a refuse method never reaches stock
                refusals.insert(name.clone(), refusal_of(e)?);
                Some(Rule::System)
            }
            Some("write_through") => {
                let owned = e
                    .get("owned_members")
                    .and_then(Value::as_array)
                    .and_then(|a| a.iter().map(|m| m.as_str().map(str::to_owned)).collect::<Option<HashSet<_>>>())
                    .ok_or("has a write_through entry without an owned_members list")?;
                Some(Rule::WriteThrough(owned))
            }
            Some("stock" | "front") => None,
            _ => return Err("has an entry with an unknown disposition"),
        };
        let switched_back = to_stock.iter().any(|t| t == "*" || *t == *name || t.strip_prefix("group:") == Some(group));
        if let (Some(rule), false) = (rule, switched_back) {
            rules.insert(name.clone(), rule);
        }
    }
    Ok(Table { names: methods.keys().cloned().collect(), rules, refusals, not_found: (103, not_found.to_owned()) })
}

#[cfg(test)]
#[path = "route_tests.rs"]
mod tests;
