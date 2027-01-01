// SPDX-License-Identifier: GPL-3.0-or-later
//! The front's way in: one JSON line `{"id","method","params"}` per connection on a Unix socket, one reply line, as the other daemons'.
use crate::server::Service;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

pub fn call(service: &Service, request: &Value) -> Value {
    let method = request["method"].as_str().unwrap_or("");
    let mut reply = json!({"jsonrpc": "2.0", "method": method, "code": 0, "events": [], "id": request["id"]});
    match method {
        "get_setting" => reply["result"] = json!({"alpaca_enable": service.enabled(), "exposing": service.exposing()}),
        // the front, twice a second while a stack start or a plan has the camera
        "hold" => service.hold(Duration::from_secs(3)),
        "set_setting" => match request["params"]["alpaca_enable"].as_bool() {
            Some(on) if { service.set_by_the_user(); service.set_enabled(on).is_ok() } => reply["result"] = json!(0),
            Some(_) => (reply["code"], reply["error"]) = (json!(207), json!("fail to operate")),
            None => (reply["code"], reply["error"]) = (json!(106), json!("expected bool param")),
        },
        _ => (reply["code"], reply["error"]) = (json!(103), json!("method not found")),
    }
    reply
}

fn one(service: &Service, mut s: UnixStream) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let mut line = String::new();
    if BufReader::new((&s).take(4096)).read_line(&mut line).is_err() {
        return;
    }
    let reply = serde_json::from_str::<Value>(&line).map_or_else(|_| json!({"jsonrpc": "2.0", "code": 100, "error": "bad request"}), |r| call(service, &r));
    let _ = writeln!(s, "{reply}");
}

pub fn bind(path: &Path) -> std::io::Result<UnixListener> {
    let _ = std::fs::remove_file(path);
    let l = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    Ok(l)
}

pub fn serve(service: &Service, listener: UnixListener) {
    for s in listener.incoming().flatten() {
        one(service, s);
    }
}
