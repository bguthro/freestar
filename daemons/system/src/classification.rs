// SPDX-License-Identifier: GPL-3.0-or-later
//! The stage 1 classification (`daemons/system/classification.json`, installed to
//! `/usr/share/freestar/system-classification.json`; schema in `docs/validation/system-classification.md`). Only what
//! the daemon acts on is kept: each method's disposition, a refusal's code and text, a write-through's owned members
//! and seed getter, and the top-level "method not found" reply. Anything missing or malformed is an error: the daemon
//! does not start on a classification it cannot trust.
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

/// The only version this daemon reads; the front checks the same number.
pub const VERSION: u64 = 1;

#[derive(Debug, PartialEq, Clone)]
pub enum Disposition {
    Answer,
    WriteThrough { owned_members: Vec<String>, seed_getter: String },
    Refuse { code: i64, error: String },
    Stock,
    Front,
}

#[derive(Debug)]
pub struct Classification {
    pub methods: HashMap<String, Disposition>,
    /// The stock reply to a name in no table: top-level `errors`, `(103, "method not found")`.
    pub not_found: (i64, String),
}

impl Classification {
    pub fn get(&self, method: &str) -> Option<&Disposition> {
        self.methods.get(method)
    }

    /// Every write-through method as `(name, owned members, seed getter)`.
    pub fn write_throughs(&self) -> impl Iterator<Item = (&str, &[String], &str)> {
        self.methods.iter().filter_map(|(name, d)| match d {
            Disposition::WriteThrough { owned_members, seed_getter } => Some((name.as_str(), owned_members.as_slice(), seed_getter.as_str())),
            _ => None,
        })
    }
}

pub fn load(path: &Path) -> Result<Classification, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn parse(text: &str) -> Result<Classification, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON ({e})"))?;
    let Some(top) = v.as_object() else { return Err("not a JSON object".into()) };
    match top.get("version").and_then(Value::as_u64) {
        Some(VERSION) => {}
        Some(n) => return Err(format!("version {n}, this daemon reads version {VERSION}")),
        None => return Err(format!("no integer version (this daemon reads version {VERSION})")),
    }
    let Some(text_103) = top.get("errors").and_then(|e| e.get("103")).and_then(Value::as_str) else {
        return Err("no top-level errors[\"103\"] text".into());
    };
    let Some(methods) = top.get("methods").and_then(Value::as_object).filter(|m| !m.is_empty()) else {
        return Err("no methods".into());
    };
    let mut out = HashMap::new();
    for (name, entry) in methods {
        out.insert(name.clone(), disposition(entry).map_err(|e| format!("method {name}: {e}"))?);
    }
    Ok(Classification { methods: out, not_found: (103, text_103.to_owned()) })
}

fn disposition(entry: &Value) -> Result<Disposition, String> {
    match entry.get("disposition").and_then(Value::as_str) {
        Some("answer") => Ok(Disposition::Answer),
        Some("stock") => Ok(Disposition::Stock),
        Some("front") => Ok(Disposition::Front),
        Some("refuse") => {
            let reply = entry.get("reply");
            let code = reply
                .and_then(|r| r.get("codes"))
                .and_then(Value::as_array)
                .and_then(|c| c.iter().filter_map(Value::as_i64).find(|c| *c != 0))
                .ok_or("refuse with no non-zero reply code")?;
            let error = reply
                .and_then(|r| r.get("errors"))
                .and_then(|e| e.get(code.to_string()))
                .and_then(Value::as_str)
                .ok_or_else(|| format!("refuse with no error text for code {code}"))?;
            Ok(Disposition::Refuse { code, error: error.to_owned() })
        }
        Some("write_through") => {
            let owned: Vec<String> = entry
                .get("owned_members")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                .filter(|o: &Vec<String>| !o.is_empty())
                .ok_or("write_through with no owned_members")?;
            let getter = entry.get("seed_getter").and_then(Value::as_str).filter(|g| !g.is_empty()).ok_or("write_through with no seed_getter")?;
            Ok(Disposition::WriteThrough { owned_members: owned, seed_getter: getter.to_owned() })
        }
        Some(d) => Err(format!("unknown disposition {d:?}")),
        None => Err("no disposition".into()),
    }
}

#[cfg(test)]
#[path = "classification_tests.rs"]
mod tests;
