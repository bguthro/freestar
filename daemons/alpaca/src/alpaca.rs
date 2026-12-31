// SPDX-License-Identifier: GPL-3.0-or-later
//! The Alpaca reply envelope and error numbers.
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Debug, Clone, PartialEq)]
pub struct Error(pub u32, pub String);

pub const NOT_IMPLEMENTED: u32 = 0x400;
pub const INVALID_VALUE: u32 = 0x401;
pub const NOT_CONNECTED: u32 = 0x407;
pub const INVALID_WHILE_PARKED: u32 = 0x408;
pub const INVALID_OPERATION: u32 = 0x40B;

/// A device member's answer: a value (null for a PUT that returns nothing) or an Alpaca error.
pub type Reply = Result<Value, Error>;

static SERVER_TRANSACTION: AtomicU32 = AtomicU32::new(0);

pub fn server_transaction() -> u32 {
    SERVER_TRANSACTION.fetch_add(1, Ordering::Relaxed) + 1
}

pub fn envelope(reply: &Reply, client_transaction: u32) -> String {
    let server = server_transaction();
    let (number, message) = reply.as_ref().err().map_or((0, ""), |e| (e.0, e.1.as_str()));
    let mut v = json!({"ClientTransactionID": client_transaction, "ServerTransactionID": server, "ErrorNumber": number, "ErrorMessage": message});
    if let Ok(value) = reply {
        if !value.is_null() {
            v["Value"] = value.clone();
        }
    }
    v.to_string()
}
