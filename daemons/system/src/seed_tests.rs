// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::classification;
use crate::test_support::{default_answer, free_port, tmpdir, FakeStock};
use serde_json::json;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

fn cls() -> Classification {
    classification::load(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/classification.json"))).unwrap()
}

fn client(port: u16) -> StockClient {
    StockClient::new(format!("127.0.0.1:{port}").parse().unwrap(), Duration::from_secs(2))
}

#[test]
fn seeding_keeps_only_the_owned_members_from_the_seed_getter() {
    let f = FakeStock::start(default_answer());
    let mut s = State::load(&tmpdir().join("system.json"));
    run(&client(f.port), &cls(), &mut s).unwrap();
    assert_eq!(s.get("set_setting"), Some(&json!({"lang": "de", "beep_volume": "close"})));
    assert_eq!(f.methods(), ["get_setting"]);
}

#[test]
fn a_seeded_value_replaces_a_stale_stored_one_and_a_missing_member_keeps_it() {
    let f = FakeStock::start(Arc::new(|m: &str, _: &Value| if m == "get_setting" { (0, json!({"lang": "fr"})) } else { (103, json!("x")) }));
    let mut s = State::load(&tmpdir().join("system.json"));
    s.set("set_setting", json!({"lang": "en", "beep_volume": "high"}));
    run(&client(f.port), &cls(), &mut s).unwrap();
    assert_eq!(s.get("set_setting"), Some(&json!({"lang": "fr", "beep_volume": "high"})));
}

#[test]
fn a_stock_error_fails_the_seed_and_changes_nothing() {
    let f = FakeStock::start(Arc::new(|_: &str, _: &Value| (500, json!("busy"))));
    let mut s = State::load(&tmpdir().join("system.json"));
    s.set("set_setting", json!({"lang": "en"}));
    assert!(run(&client(f.port), &cls(), &mut s).is_err());
    assert_eq!(s.get("set_setting"), Some(&json!({"lang": "en"})));
    assert!(run(&client(free_port()), &cls(), &mut s).is_err());
}

#[test]
fn seeding_retries_while_stock_refuses_and_ready_comes_only_after_it() {
    let port = free_port();
    let state = Arc::new(Mutex::new(State::load(&tmpdir().join("system.json"))));
    let ready = Arc::new(AtomicBool::new(false));
    let order = Arc::new(Mutex::new(Vec::<String>::new()));
    let (st, rd, ord) = (state.clone(), ready.clone(), order.clone());
    let c = client(port);
    let t = std::thread::spawn(move || {
        until_seeded(&c, &cls(), &st, Duration::from_millis(10), Duration::from_millis(40), || {
            ord.lock().unwrap().push("ready".into());
            rd.store(true, Ordering::SeqCst);
        })
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(!ready.load(Ordering::SeqCst), "ready before stock answered");
    // stock comes up late
    let f = FakeStock::start_on(TcpListener::bind(("127.0.0.1", port)).unwrap(), {
        let ord = order.clone();
        let inner = default_answer();
        Arc::new(move |m: &str, p: &Value| {
            ord.lock().unwrap().push(m.to_owned());
            inner(m, p)
        })
    });
    let t0 = Instant::now();
    while !ready.load(Ordering::SeqCst) {
        assert!(t0.elapsed() < Duration::from_secs(5), "never ready");
        std::thread::sleep(Duration::from_millis(10));
    }
    let attempts = t.join().unwrap();
    assert!(attempts >= 3, "retried while refused: {attempts} attempts");
    assert_eq!(*order.lock().unwrap(), ["get_setting", "ready"]);
    assert_eq!(state.lock().unwrap().get("set_setting"), Some(&json!({"lang": "de", "beep_volume": "close"})));
    assert_eq!(f.methods(), ["get_setting"]);
}

#[test]
fn the_backoff_doubles_up_to_the_cap() {
    let mut b = Backoff::new(Duration::from_secs(1), Duration::from_secs(10));
    let seq: Vec<u64> = (0..6).map(|_| b.next_delay().as_secs()).collect();
    assert_eq!(seq, [1, 2, 4, 8, 10, 10]);
}
