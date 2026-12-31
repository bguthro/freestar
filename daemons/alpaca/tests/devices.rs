// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_alpaca::alpaca::{Reply, INVALID_VALUE, NOT_CONNECTED, NOT_IMPLEMENTED};
use freestar_alpaca::focuser::Focuser;
use freestar_alpaca::http::Request;
use freestar_alpaca::server::Device;
use freestar_alpaca::switch::Switch;
use freestar_alpaca::wheel::Wheel;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

type Calls = Arc<Mutex<Vec<(String, Value)>>>;
type Answer = fn(&str, &Value) -> Value;

fn reply(request: &str, calls: &Calls, answer: Answer) -> String {
    let v: Value = serde_json::from_str(request).unwrap();
    let method = v["method"].as_str().unwrap().to_string();
    calls.lock().unwrap().push((method.clone(), v["params"].clone()));
    json!({"jsonrpc": "2.0", "method": method, "result": answer(&method, &v["params"]), "code": 0, "id": v["id"]}).to_string()
}

/// A daemon on a Unix socket: one request a connection.
fn daemon(name: &str, answer: Answer) -> (PathBuf, Calls) {
    let path = std::env::temp_dir().join(format!("al-{name}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path).unwrap();
    let calls: Calls = Arc::default();
    let c = calls.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut line = String::new();
            let _ = BufReader::new(&s).read_line(&mut line);
            let _ = writeln!(&s, "{}", reply(&line, &c, answer));
        }
    });
    (path, calls)
}


fn ask_arc(d: &dyn Device, method: &str, member: &str, params: &[(&str, &str)]) -> Result<Reply, u16> {
    let params = params.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.to_string())).collect();
    d.handle(member, &Request { method: method.into(), path: String::new(), params, imagebytes: false })
}

fn get(d: &dyn Device, member: &str, params: &[(&str, &str)]) -> Value {
    ask_arc(d, "GET", member, params).unwrap().unwrap_or_else(|e| panic!("{member}: {e:?}"))
}

fn put(d: &dyn Device, member: &str, params: &[(&str, &str)]) -> Reply {
    ask_arc(d, "PUT", member, params).unwrap()
}

fn on(d: &dyn Device) {
    assert_eq!(ask_arc(d, "GET", "position", &[]).unwrap().unwrap_err().0, NOT_CONNECTED);
    put(d, "connected", &[("Connected", "True")]).unwrap();
}

#[test]
fn the_focuser_moves_over_its_travel() {
    let (path, calls) = daemon("focus", |m, _| match m {
        "get_focuser_position" => json!(1563),
        "get_focuser_state" => json!({"state": "moving"}),
        _ => json!(0),
    });
    let f = Focuser::new(path);
    assert_eq!(f.kind(), ("focuser", "Focuser"));
    on(&f);
    for (member, want) in [("absolute", json!(true)), ("position", json!(1563)), ("ismoving", json!(true)), ("maxstep", json!(2600)), ("maxincrement", json!(2600)), ("tempcompavailable", json!(false))] {
        assert_eq!(get(&f, member, &[]), want, "{member}");
    }
    put(&f, "move", &[("Position", "1600")]).unwrap();
    put(&f, "halt", &[]).unwrap();
    assert_eq!(put(&f, "move", &[("Position", "2601")]).unwrap_err().0, INVALID_VALUE);
    assert_eq!(ask_arc(&f, "GET", "temperature", &[]).unwrap().unwrap_err().0, NOT_IMPLEMENTED);
    let sent: Vec<_> = calls.lock().unwrap().iter().filter(|c| !c.0.starts_with("get_")).cloned().collect();
    assert_eq!(sent, [("move_focuser".to_string(), json!({"step": 1600, "ret_step": true})), ("stop_focuser".to_string(), json!({}))]);
}

#[test]
fn the_wheel_has_three_slots() {
    let (path, calls) = daemon("wheel", |m, _| if m == "get_wheel_position" { json!(-1) } else { json!(0) });
    let w = Wheel::new(path);
    assert_eq!(w.kind(), ("filterwheel", "FilterWheel"));
    on(&w);
    assert_eq!(get(&w, "names", &[]), json!(["Dark", "IR cut", "Light pollution"]));
    assert_eq!(get(&w, "focusoffsets", &[]), json!([0, 0, 0]));
    assert_eq!(get(&w, "position", &[]), json!(-1));
    put(&w, "position", &[("Position", "2")]).unwrap();
    assert_eq!(put(&w, "position", &[("Position", "3")]).unwrap_err().0, INVALID_VALUE);
    assert!(calls.lock().unwrap().contains(&("set_wheel_position".to_string(), json!([2]))));
}

#[test]
fn a_daemon_that_is_down_is_not_connected() {
    let f = Focuser::new(PathBuf::from("/nonexistent.sock"));
    assert_eq!(put(&f, "connected", &[("Connected", "True")]).unwrap_err().0, NOT_CONNECTED);
}

/// The stock imager's loopback port, one connection kept, with a heater that remembers.
fn stock() -> (std::net::SocketAddr, Calls) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let calls: Calls = Arc::default();
    let c = calls.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut out = s.try_clone().unwrap();
            let mut heater = (false, 100.0);
            for line in BufReader::new(s).lines().map_while(Result::ok) {
                let v: Value = serde_json::from_str(&line).unwrap();
                c.lock().unwrap().push((v["method"].as_str().unwrap().into(), v["params"].clone()));
                if let Some(h) = v["params"].get("heater") {
                    let state = h["state"] == true;
                    heater = (state, if state { h["value"].as_f64().unwrap() } else { 100.0 });
                }
                let result = if v["method"] == "pi_output_get2" { json!({"type": "other", "state": heater.0, "value": heater.1}) } else { json!(0) };
                let _ = write!(out, "{}\r\n", json!({"method": v["method"], "code": 0, "result": result, "id": v["id"]}));
            }
        }
    });
    (addr, calls)
}

#[test]
fn the_dew_heater_is_one_switch_from_0_to_100() {
    let (addr, calls) = stock();
    let s = Switch::new(addr);
    assert_eq!(s.kind(), ("switch", "Switch"));
    put(&s, "connected", &[("Connected", "True")]).unwrap();
    let id = [("Id", "0")];
    assert_eq!(get(&s, "maxswitch", &[]), json!(1));
    assert_eq!((get(&s, "getswitchname", &id), get(&s, "maxswitchvalue", &id), get(&s, "switchstep", &id), get(&s, "canwrite", &id)), (json!("Dew heater"), json!(100), json!(1), json!(true)));
    // off, stock reports 100: that is not the power
    assert_eq!((get(&s, "getswitchvalue", &id), get(&s, "getswitch", &id)), (json!(0), json!(false)));
    put(&s, "setswitchvalue", &[("Id", "0"), ("Value", "35")]).unwrap();
    assert_eq!((get(&s, "getswitchvalue", &id), get(&s, "getswitch", &id)), (json!(35), json!(true)));
    put(&s, "setswitch", &[("Id", "0"), ("State", "False")]).unwrap();
    assert_eq!(get(&s, "getswitchvalue", &id), json!(0));
    assert!(calls.lock().unwrap().contains(&("pi_output_set2".to_string(), json!({"heater": {"state": true, "value": 35}}))));
    assert_eq!(put(&s, "setswitchvalue", &[("Id", "0"), ("Value", "101")]).unwrap_err().0, INVALID_VALUE);
    assert_eq!(ask_arc(&s, "GET", "getswitch", &[("Id", "1")]).unwrap().unwrap_err().0, INVALID_VALUE);
}
