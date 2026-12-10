// SPDX-License-Identifier: GPL-3.0-or-later
//! `set_setting` write-through. The front sends it here only after stock replied 0, and only when every member is
//! owned; Freestar keeps the values in `State` and replies as stock did, with no event (stock already sent `Setting`).
use crate::classification::{self, Classification};
use crate::handlers::{register_all, write_throughs, Paths};
use crate::seed;
use crate::server::{bind, spawn, Ctx, Options, Router};
use crate::state::State;
use crate::stock::StockClient;
use crate::test_support::{default_answer, free_port, tmpdir, FakeStock};
use crate::Broadcaster;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CLS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/classification.json");

fn cls() -> Classification {
    classification::load(Path::new(CLS)).unwrap()
}

fn entry() -> Value {
    let raw: Value = serde_json::from_str(&std::fs::read_to_string(CLS).unwrap()).unwrap();
    raw["methods"]["set_setting"].clone()
}

fn ctx_at(path: &Path) -> Ctx {
    Ctx {
        state: Arc::new(Mutex::new(State::load(path))),
        stock: StockClient::new(format!("127.0.0.1:{}", free_port()).parse().unwrap(), Duration::from_millis(100)),
        events: Broadcaster::new(),
    }
}

fn state_file() -> PathBuf {
    tmpdir().join("system.json")
}

fn router() -> Router {
    let c = cls();
    let hs = write_throughs(&c);
    hs.into_iter().fold(Router::new(Arc::new(c)), |r, (n, h)| r.with(&n, h))
}

fn ask(r: &Router, ctx: &Ctx, params: Option<Value>) -> Value {
    let mut req = json!({"method": "set_setting", "id": 42});
    if let Some(p) = params {
        req["params"] = p;
    }
    let out = r.answer_line(req.to_string().as_bytes(), ctx);
    assert!(out.ends_with("\r\n"), "{out:?}");
    serde_json::from_str(out.trim_end()).unwrap()
}

fn keys(v: &Value) -> Vec<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

/// The reply is the stock shape for its code: 0 with integer result 0, or the entry's text for an error code.
fn check_reply(reply: &Value) {
    let spec = &entry()["reply"];
    let code = reply["code"].as_i64().unwrap();
    assert!(spec["codes"].as_array().unwrap().contains(&json!(code)), "code {code} not in the entry ({reply})");
    assert_eq!((&reply["method"], &reply["id"]), (&json!("set_setting"), &json!(42)));
    if code == 0 {
        assert_eq!(keys(reply), ["jsonrpc", "Timestamp", "method", "result", "code", "id"]);
        assert_eq!(spec["result"], "integer");
        assert_eq!(reply["result"], json!(0), "stock replies result int 0");
    } else {
        assert_eq!(keys(reply), ["jsonrpc", "Timestamp", "method", "error", "code", "id"]);
        assert_eq!(reply["error"], spec["errors"][code.to_string()]);
    }
}

fn stored(ctx: &Ctx) -> Option<Value> {
    ctx.state.lock().unwrap().get("set_setting").cloned()
}

#[test]
fn the_handler_owns_exactly_the_classifications_owned_members() {
    let c = cls();
    let wts: Vec<_> = c.write_throughs().collect();
    assert_eq!(wts.len(), 1, "stage 1 has one write-through method");
    let (name, owned, getter) = wts[0];
    assert_eq!((name, getter), ("set_setting", "get_setting"));
    assert_eq!(owned, ["lang", "beep_volume"]);
    // every write-through method has a handler, and nothing else is built here
    let built: Vec<String> = write_throughs(&c).into_iter().map(|(n, _)| n).collect();
    assert_eq!(built, ["set_setting"]);
}

#[test]
fn owned_members_are_stored_saved_and_answered_with_stock_success() {
    let path = state_file();
    let ctx = ctx_at(&path);
    let r = router();
    let v = ask(&r, &ctx, Some(json!({"lang": "fr"})));
    check_reply(&v);
    assert_eq!(v["code"], 0);
    assert_eq!(stored(&ctx), Some(json!({"lang": "fr"})));
    assert_eq!(State::load(&path).get("set_setting"), Some(&json!({"lang": "fr"})));
    // a later write merges: lang stays
    check_reply(&ask(&r, &ctx, Some(json!({"beep_volume": "high"}))));
    assert_eq!(stored(&ctx), Some(json!({"lang": "fr", "beep_volume": "high"})));
    assert_eq!(State::load(&path).get("set_setting"), Some(&json!({"lang": "fr", "beep_volume": "high"})));
    // both at once, overwriting
    check_reply(&ask(&r, &ctx, Some(json!({"lang": "en", "beep_volume": "close"}))));
    assert_eq!(State::load(&path).get("set_setting"), Some(&json!({"lang": "en", "beep_volume": "close"})));
}

#[test]
fn other_state_is_kept_when_a_setting_is_saved() {
    let path = state_file();
    std::fs::write(&path, r#"{"other": {"x": 1}, "set_setting": {"lang": "de"}}"#).unwrap();
    let ctx = ctx_at(&path);
    check_reply(&ask(&router(), &ctx, Some(json!({"beep_volume": "low"}))));
    let back = State::load(&path);
    assert_eq!(back.get("other"), Some(&json!({"x": 1})));
    assert_eq!(back.get("set_setting"), Some(&json!({"lang": "de", "beep_volume": "low"})));
}

#[test]
fn values_are_stored_as_received_whatever_their_type() {
    // stock is the authority and already accepted them; Freestar does not second-guess
    for value in [json!(3), json!(2.5), json!({"nested": [1, "x"]}), json!(" ODD\nvalue "), json!(null), json!(true)] {
        let path = state_file();
        let ctx = ctx_at(&path);
        let v = ask(&router(), &ctx, Some(json!({"beep_volume": value.clone()})));
        assert_eq!(v["code"], 0, "{value}");
        check_reply(&v);
        assert_eq!(State::load(&path).get("set_setting"), Some(&json!({"beep_volume": value})));
    }
}

#[test]
fn an_unowned_member_is_refused_with_105_and_nothing_is_stored() {
    for params in [
        json!({"lang": "fr", "temp_unit": "F"}),
        json!({"auto_power_off": true}),
        json!({"guest_mode": true}),
        json!({"beep_volume": "low", "master_cli": true}),
        json!({"cli_name": "x"}),
    ] {
        let path = state_file();
        std::fs::write(&path, r#"{"set_setting": {"lang": "de"}}"#).unwrap();
        let before = std::fs::read(&path).unwrap();
        let ctx = ctx_at(&path);
        let v = ask(&router(), &ctx, Some(params.clone()));
        assert_eq!(v["code"], 105, "{params}");
        check_reply(&v);
        assert_eq!(stored(&ctx), Some(json!({"lang": "de"})), "{params}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "{params}: the file must not change");
    }
}

#[test]
fn params_that_are_not_a_member_object_are_refused_with_102() {
    for params in [None, Some(json!({})), Some(json!(["lang", "fr"])), Some(json!("lang")), Some(json!(null))] {
        let path = state_file();
        let ctx = ctx_at(&path);
        let v = ask(&router(), &ctx, params.clone());
        assert_eq!(v["code"], 102, "{params:?}");
        check_reply(&v);
        assert_eq!(stored(&ctx), None);
        assert!(!path.exists(), "{params:?}: nothing saved");
    }
}

#[test]
fn a_save_failure_still_answers_0_and_keeps_the_value_in_memory() {
    // stock has already applied it, and the next start re-seeds from stock
    let dir = tmpdir();
    let blocker = dir.join("not-a-folder");
    std::fs::write(&blocker, b"").unwrap();
    let ctx = ctx_at(&blocker.join("system.json"));
    let v = ask(&router(), &ctx, Some(json!({"lang": "it"})));
    assert_eq!(v["code"], 0);
    check_reply(&v);
    assert_eq!(stored(&ctx), Some(json!({"lang": "it"})));
}

#[test]
fn set_setting_is_registered_on_the_daemons_startup_path() {
    let c = cls();
    let _g = crate::test_support::REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    register_all(&Paths::default(), &c);
    let r = Router::from_registry(Arc::new(c));
    let path = state_file();
    let ctx = ctx_at(&path);
    let v = ask(&r, &ctx, Some(json!({"lang": "ja"})));
    assert_eq!(v["code"], 0, "{v}");
    assert_eq!(State::load(&path).get("set_setting"), Some(&json!({"lang": "ja"})));
}

#[test]
fn no_event_follows_the_reply() {
    // stock emits Setting during the write-through; a second one would reach the client twice
    let path = state_file();
    let ctx = Arc::new(ctx_at(&path));
    let srv = spawn(bind("127.0.0.1:0").unwrap(), Arc::new(router()), ctx, Arc::new(AtomicBool::new(true)), Options::default()).unwrap();
    let s = TcpStream::connect(srv.addr).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    let (mut w, mut r) = (s.try_clone().unwrap(), BufReader::new(s));
    w.write_all(b"{\"method\":\"set_setting\",\"params\":{\"lang\":\"fr\"},\"id\":7}\r\n").unwrap();
    let mut l = String::new();
    r.read_line(&mut l).unwrap();
    let reply: Value = serde_json::from_str(l.trim_end()).unwrap();
    assert_eq!((&reply["method"], &reply["id"], &reply["code"]), (&json!("set_setting"), &json!(7), &json!(0)));
    let mut more = String::new();
    match r.read_line(&mut more) {
        Err(e) => assert!(matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut), "{e}"),
        Ok(n) => panic!("expected nothing after the reply, got {n} bytes: {more:?}"),
    }
}

#[test]
fn after_a_restart_the_value_seeded_from_stock_wins_over_a_stale_file() {
    let path = state_file();
    {
        // before the restart: Freestar stored values that stock has since changed
        let ctx = ctx_at(&path);
        check_reply(&ask(&router(), &ctx, Some(json!({"lang": "fr", "beep_volume": "high"}))));
    }
    assert_eq!(State::load(&path).get("set_setting"), Some(&json!({"lang": "fr", "beep_volume": "high"})));
    // restart: load the stale file, then seed from stock (get_setting gives lang "de", beep_volume "close")
    let fake = FakeStock::start(default_answer());
    let stock = StockClient::new(format!("127.0.0.1:{}", fake.port).parse().unwrap(), Duration::from_secs(2));
    let mut state = State::load(&path);
    seed::run(&stock, &cls(), &mut state).unwrap();
    assert_eq!(state.get("set_setting"), Some(&json!({"lang": "de", "beep_volume": "close"})));
    assert_eq!(fake.methods(), ["get_setting"]);
    // and a write after the restart builds on the seeded values
    let ctx = Ctx { state: Arc::new(Mutex::new(state)), stock, events: Broadcaster::new() };
    check_reply(&ask(&router(), &ctx, Some(json!({"lang": "es"}))));
    assert_eq!(State::load(&path).get("set_setting"), Some(&json!({"lang": "es", "beep_volume": "close"})));
}
