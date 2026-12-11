// SPDX-License-Identifier: GPL-3.0-or-later
//! Driven from `classification.json` itself, so a new `answer` entry without a handler, or a handler whose reply
//! drifts from the entry's `reply`, fails here.
use super::*;
use crate::classification::{self, Classification};
use crate::server::{bind, spawn, Ctx, Options, Reply, Router};
use crate::state::State;
use crate::stock::StockClient;
use crate::test_support::{free_port, tmpdir};
use crate::Broadcaster;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CLS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/classification.json");

fn raw() -> Value {
    serde_json::from_str(&std::fs::read_to_string(CLS).unwrap()).unwrap()
}

/// The `answer` entries of a raw classification, by name, in file order.
fn answers(raw: &Value) -> Vec<(String, Value)> {
    raw["methods"].as_object().unwrap().iter().filter(|(_, e)| e["disposition"] == "answer").map(|(n, e)| (n.clone(), e.clone())).collect()
}

fn ctx() -> Arc<Ctx> {
    Arc::new(Ctx {
        state: Arc::new(Mutex::new(State::load(&tmpdir().join("system.json")))),
        stock: StockClient::new(format!("127.0.0.1:{}", free_port()).parse().unwrap(), Duration::from_millis(100)),
        events: Broadcaster::new(),
    })
}

/// Paths into a fresh temp folder: a time zone file holding `tz` (none when `None`), and no reboot marker.
fn paths(tz: Option<&[u8]>) -> Paths {
    let d = tmpdir();
    let p = Paths { timezone: d.join("timezone"), reboot_marker: d.join("zwo").join("mini_boot_updated") };
    if let Some(tz) = tz {
        std::fs::write(&p.timezone, tz).unwrap();
    }
    p
}

fn router_with(cls: Classification, handlers: Vec<(&'static str, Box<dyn Handler>)>) -> Router {
    handlers.into_iter().fold(Router::new(Arc::new(cls)), |r, (n, h)| r.with(n, h))
}

fn router(p: &Paths) -> Router {
    router_with(classification::load(Path::new(CLS)).unwrap(), all(p))
}

fn ask(r: &Router, method: &str, params: Option<Value>) -> Value {
    let mut req = json!({"method": method, "id": 42});
    if let Some(p) = params {
        req["params"] = p;
    }
    let out = r.answer_line(req.to_string().as_bytes(), &ctx());
    assert!(out.ends_with("\r\n"), "{out:?}");
    serde_json::from_str(out.trim_end()).unwrap()
}

fn keys(v: &Value) -> Vec<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

/// `v` has the type `spec` names (`"string"`, `"integer"`, `"boolean"`), or, for an object spec, the same members
/// in the same order, each of its type.
fn check_type(method: &str, spec: &Value, v: &Value) {
    match spec {
        Value::String(t) => {
            let ok = match t.as_str() {
                "string" => v.is_string(),
                "integer" => v.is_i64() || v.is_u64(),
                "boolean" => v.is_boolean(),
                other => panic!("{method}: unknown reply type {other:?} in the classification"),
            };
            assert!(ok, "{method}: {v} is not a {t}");
        }
        Value::Object(members) => {
            let got = v.as_object().unwrap_or_else(|| panic!("{method}: {v} is not an object"));
            assert_eq!(got.keys().collect::<Vec<_>>(), members.keys().collect::<Vec<_>>(), "{method}: member set or order");
            for (k, t) in members {
                check_type(method, t, &got[k]);
            }
        }
        other => panic!("{method}: a success reply but the classification's reply.result is {other}"),
    }
}

/// The wire reply `reply` to `method` matches the classification entry's `reply`: its code is one of `codes`, a
/// success carries a `result` of the given type, an error carries the entry's text for its code and no `result`.
fn check_reply(method: &str, entry: &Value, reply: &Value) {
    let spec = &entry["reply"];
    let code = reply["code"].as_i64().unwrap();
    let codes: Vec<i64> = spec["codes"].as_array().unwrap().iter().map(|c| c.as_i64().unwrap()).collect();
    assert!(codes.contains(&code), "{method}: code {code} not in {codes:?} ({reply})");
    assert_eq!(reply["method"], method);
    assert_eq!(reply["id"], 42);
    if code == 0 {
        assert_eq!(keys(reply), ["jsonrpc", "Timestamp", "method", "result", "code", "id"], "{method}");
        check_type(method, &spec["result"], &reply["result"]);
    } else {
        assert_eq!(keys(reply), ["jsonrpc", "Timestamp", "method", "error", "code", "id"], "{method}");
        assert_eq!(reply["error"], spec["errors"][code.to_string()], "{method}: error text for {code}");
    }
}

#[test]
fn every_answer_method_in_the_classification_has_a_handler() {
    let built: Vec<&str> = all(&Paths::default()).into_iter().map(|(n, _)| n).collect();
    let entries = answers(&raw());
    assert!(!entries.is_empty());
    for (name, _) in &entries {
        assert!(built.contains(&name.as_str()), "answer method {name} has no handler");
    }
    // and nothing is built for a method that is not `answer`
    for name in &built {
        assert!(entries.iter().any(|(n, _)| n == name), "{name} has a handler but is not an answer method");
    }
}

#[test]
fn every_answer_reply_matches_its_classification_reply_entry_whatever_the_params() {
    let p = paths(Some(b"Europe/Berlin\n"));
    let r = router(&p);
    for (name, entry) in answers(&raw()) {
        for params in [None, Some(json!({})), Some(json!(["x", 1])), Some(json!({"cmd": "junk"}))] {
            check_reply(&name, &entry, &ask(&r, &name, params));
        }
    }
}

#[test]
fn test_connection_is_server_connected() {
    let v = ask(&router(&paths(None)), "test_connection", None);
    assert_eq!((&v["result"], &v["code"]), (&json!("server connected!"), &json!(0)));
}

#[test]
fn test_is_always_int_0() {
    let v = ask(&router(&paths(None)), "test", Some(json!({"anything": true})));
    assert_eq!((&v["result"], &v["code"]), (&json!(0), &json!(0)));
}

#[test]
fn need_reboot_is_true_only_while_the_marker_exists() {
    let p = paths(None);
    let r = router(&p);
    assert_eq!(ask(&r, "need_reboot", None)["result"], json!(false));
    std::fs::create_dir_all(p.reboot_marker.parent().unwrap()).unwrap();
    std::fs::write(&p.reboot_marker, b"").unwrap();
    assert_eq!(ask(&r, "need_reboot", None)["result"], json!(true));
    std::fs::remove_file(&p.reboot_marker).unwrap();
    assert_eq!(ask(&r, "need_reboot", None)["result"], json!(false));
}

#[test]
fn get_power_supply_is_always_210_not_supported() {
    let v = ask(&router(&paths(None)), "get_power_supply", None);
    assert_eq!((&v["error"], &v["code"]), (&json!("not supported"), &json!(210)));
    assert!(v.get("result").is_none());
}

/// 2026-07-04 12:34:56 UTC.
const FIXED: i64 = 1_783_168_496;

fn fixed() -> i64 {
    FIXED
}

#[test]
fn pi_get_time_gives_the_local_time_of_the_clock_in_member_order() {
    let p = paths(Some(b"Europe/Berlin\n"));
    let r = Router::new(Arc::new(classification::load(Path::new(CLS)).unwrap())).with("pi_get_time", Box::new(time::PiGetTime::with_clock(p.timezone.clone(), fixed)));
    let v = ask(&r, "pi_get_time", None);
    assert_eq!(keys(&v["result"]), ["year", "mon", "day", "hour", "min", "sec", "time_zone"]);
    let t = time::local_time(FIXED).unwrap();
    let res = &v["result"];
    assert_eq!(
        [&res["year"], &res["mon"], &res["day"], &res["hour"], &res["min"], &res["sec"]],
        [&json!(t.year), &json!(t.mon), &json!(t.day), &json!(t.hour), &json!(t.min), &json!(t.sec)]
    );
    // mid-year, midday UTC: the same year and month in every zone (the day may differ by one)
    assert_eq!((t.year, t.mon), (2026, 7));
}

#[test]
fn pi_get_time_on_the_system_clock_is_now() {
    let r = router(&paths(Some(b"UTC\n")));
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let before = time::local_time(now()).unwrap();
    let v = ask(&r, "pi_get_time", None)["result"].clone();
    let after = time::local_time(now()).unwrap();
    let got = [&v["year"], &v["mon"], &v["day"], &v["hour"], &v["min"], &v["sec"]];
    let as_json = |t: time::LocalTime| [json!(t.year), json!(t.mon), json!(t.day), json!(t.hour), json!(t.min), json!(t.sec)];
    let (b, a) = (as_json(before), as_json(after));
    assert!(got.iter().zip(b.iter()).all(|(g, x)| *g == x) || got.iter().zip(a.iter()).all(|(g, x)| *g == x), "{v} vs {before:?}..{after:?}");
}

#[test]
fn pi_get_time_strips_the_timezone_files_trailing_line_end_as_stock_does() {
    // stock strips the trailing newline (seen on the unit 2026-12-10); leading and interior characters stay
    for (tz, want) in [
        (&b"Asia/Shanghai\n"[..], "Asia/Shanghai"),
        (b"Europe/Paris\r\n", "Europe/Paris"),
        (b"America/New_York", "America/New_York"),
        (b" Etc/GMT+5 x\n", " Etc/GMT+5 x"),
    ] {
        let v = ask(&router(&paths(Some(tz))), "pi_get_time", None);
        assert_eq!(v["code"], 0, "{tz:?}");
        assert_eq!(v["result"]["time_zone"], json!(want), "{tz:?}");
    }
}

#[test]
fn pi_get_time_is_207_when_the_timezone_file_is_missing_or_empty() {
    let entry = answers(&raw()).into_iter().find(|(n, _)| n == "pi_get_time").unwrap().1;
    // a file holding only a line end is empty once stripped
    for p in [paths(None), paths(Some(b"")), paths(Some(b"\n")), paths(Some(b"\r\n"))] {
        let v = ask(&router(&p), "pi_get_time", None);
        assert_eq!((&v["error"], &v["code"]), (&json!("fail to operate"), &json!(207)));
        check_reply("pi_get_time", &entry, &v);
    }
    // a folder where the file should be cannot be read either
    let p = paths(None);
    std::fs::create_dir_all(&p.timezone).unwrap();
    assert_eq!(ask(&router(&p), "pi_get_time", None)["code"], 207);
}

/// Days from 1970-01-01 to the given civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

#[test]
fn local_time_is_the_epoch_in_the_local_zone() {
    // new year, a leap day, both sides of the usual DST changes, the stage's date, 2037
    for t in [0, 946_684_799, 951_782_400, 1_711_846_800, 1_730_595_600, FIXED, 1_796_947_200, 2_145_916_799] {
        let lt = time::local_time(t).unwrap_or_else(|| panic!("no local time for {t}"));
        assert!((1..=12).contains(&lt.mon) && (1..=31).contains(&lt.day) && (0..=23).contains(&lt.hour), "{lt:?}");
        assert!((0..=59).contains(&lt.min) && (0..=60).contains(&lt.sec), "{lt:?}");
        let back = days_from_civil(lt.year, lt.mon, lt.day) * 86_400 + lt.hour * 3600 + lt.min * 60 + lt.sec - lt.gmtoff;
        assert_eq!(back, t, "{lt:?}");
    }
}

// --- events: any `answer` entry with events must have them sent after its reply ---

/// For each `answer` entry of `raw` with a non-empty `events` list, asks `router` over TCP and checks that the reply
/// line comes first and then one event line per listed event, in order. Returns how many entries it checked.
fn events_follow_reply(raw: &Value, router: Router) -> usize {
    let evented: Vec<(String, Vec<String>)> = answers(raw)
        .into_iter()
        .filter_map(|(n, e)| {
            let ev: Vec<String> = e["events"].as_array()?.iter().map(|x| x.as_str().unwrap().to_owned()).collect();
            (!ev.is_empty()).then_some((n, ev))
        })
        .collect();
    if evented.is_empty() {
        return 0;
    }
    let ready = Arc::new(AtomicBool::new(true));
    let srv = spawn(bind("127.0.0.1:0").unwrap(), Arc::new(router), ctx(), ready, Options::default()).unwrap();
    let s = TcpStream::connect(srv.addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let (mut w, mut r) = (s.try_clone().unwrap(), BufReader::new(s));
    let mut line = || {
        let mut l = String::new();
        r.read_line(&mut l).unwrap();
        serde_json::from_str::<Value>(l.trim_end()).unwrap_or_else(|_| panic!("not a JSON line: {l:?}"))
    };
    for (name, events) in &evented {
        w.write_all(format!("{{\"method\":\"{name}\",\"id\":7}}\r\n").as_bytes()).unwrap();
        let reply = line();
        assert_eq!((&reply["method"], &reply["id"]), (&json!(name), &json!(7)), "{name}: the reply must come first, got {reply}");
        for ev in events {
            let e = line();
            assert_eq!(e["Event"], json!(ev), "{name}: expected event {ev} after the reply, got {e}");
        }
    }
    evented.len()
}

#[test]
fn every_answer_entrys_events_are_sent_after_its_reply() {
    let raw = raw();
    let want = answers(&raw).iter().filter(|(_, e)| e["events"].as_array().is_some_and(|a| !a.is_empty())).count();
    assert_eq!(events_follow_reply(&raw, router(&paths(Some(b"UTC\n")))), want);
}

/// Replies 0, then names the `FakeEvent` to follow.
struct Evented;
impl Handler for Evented {
    fn call(&self, _: &str, _: Option<&Value>, _: &Ctx) -> Reply {
        Reply::OkThen(json!(0), vec![json!({"Event": "FakeEvent", "x": 1})])
    }
}

#[test]
fn an_answer_entry_with_events_gets_them_after_the_reply() {
    let mut raw = raw();
    raw["methods"]["fake_evented"] = json!({
        "group": "info", "disposition": "answer", "events": ["FakeEvent"],
        "reply": {"result": "integer", "codes": [0], "errors": {}}
    });
    let cls = classification::parse(&raw.to_string()).unwrap();
    let mut handlers = all(&paths(Some(b"UTC\n")));
    handlers.push(("fake_evented", Box::new(Evented)));
    assert_eq!(events_follow_reply(&raw, router_with(cls, handlers)), 1);
}
