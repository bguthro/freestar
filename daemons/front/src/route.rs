// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a decrypted request goes: the stock imager, `freestar-system`, or both in turn (write-through), by the method
//! classification (`daemons/system/classification.json`) and `front.json`'s `to_stock`. Anything not plainly Freestar's
//! goes to stock: unknown methods, the handshake's `front` methods, mixed batches, and a write-through with any member
//! Freestar does not own. Nothing here logs request contents.
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The stock imager, as in stage 0.
    Stock,
    /// `freestar-system` answers (an `answer` or `refuse` method).
    System,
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
}

impl Routes {
    /// Reads the classification and applies `to_stock` (method names, or `group:<name>`). A missing or malformed file,
    /// or one whose `version` is not 1, gives a table that sends everything to stock, with one warning.
    pub fn load(path: &Path, to_stock: &[String]) -> Routes {
        let parsed = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))
            .and_then(|t| parse(&t, to_stock).map_err(|e| format!("{} {e}", path.display())));
        match parsed {
            Ok(rules) => Routes { rules },
            Err(e) => {
                crate::warn_once("classification", &format!("classification {e}; routing every method to the stock imager"));
                Routes { rules: HashMap::new() }
            }
        }
    }

    /// The target of one request line (an object, or a batch whose elements all share a System target).
    pub fn target(&self, request_text: &str) -> Target {
        if self.rules.is_empty() {
            return Target::Stock;
        }
        match serde_json::from_str::<Value>(request_text) {
            Ok(Value::Array(a)) if !a.is_empty() && a.iter().all(|e| self.one(e) == Target::System) => Target::System,
            Ok(v @ Value::Object(_)) => self.one(&v),
            _ => Target::Stock,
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

fn parse(text: &str, to_stock: &[String]) -> Result<HashMap<String, Rule>, &'static str> {
    let v: Value = serde_json::from_str(text).map_err(|_| "is not valid JSON")?;
    if v.get("version").and_then(Value::as_u64) != Some(VERSION) {
        return Err("is not version 1");
    }
    let methods = v.get("methods").and_then(Value::as_object).ok_or("has no \"methods\" object")?;
    let mut rules = HashMap::new();
    for (name, e) in methods {
        let group = e.get("group").and_then(Value::as_str).ok_or("has an entry without a group")?;
        let rule = match e.get("disposition").and_then(Value::as_str) {
            Some("answer" | "refuse") => Some(Rule::System),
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
        let switched_back = to_stock.iter().any(|t| *t == *name || t.strip_prefix("group:") == Some(group));
        if let (Some(rule), false) = (rule, switched_back) {
            rules.insert(name.clone(), rule);
        }
    }
    Ok(rules)
}

#[cfg(test)]
#[path = "route_tests.rs"]
mod tests;
