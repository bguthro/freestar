// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::test_support::{default_answer, free_port, stock_settings, FakeStock};
use serde_json::json;
use std::sync::Arc;

fn client(port: u16) -> StockClient {
    StockClient::new(format!("127.0.0.1:{port}").parse().unwrap(), Duration::from_secs(2))
}

#[test]
fn a_call_skips_events_and_returns_the_result_of_its_own_reply() {
    let f = FakeStock::start(default_answer());
    assert_eq!(client(f.port).call("get_setting", None).unwrap(), stock_settings());
    assert_eq!(f.methods(), ["get_setting"]);
}

#[test]
fn params_reach_stock() {
    let f = FakeStock::start(Arc::new(|_m: &str, p: &Value| (0, p.clone())));
    assert_eq!(client(f.port).call("echo", Some(&json!({"a": [1]}))).unwrap(), json!({"a": [1]}));
}

#[test]
fn a_non_zero_code_is_an_error_with_its_text() {
    let f = FakeStock::start(default_answer());
    match client(f.port).call("nope", None) {
        Err(StockError::Code { code: 103, error }) => assert_eq!(error, "method not found"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_refused_connection_is_a_connect_error() {
    assert!(matches!(client(free_port()).call("get_setting", None), Err(StockError::Connect(_))));
}

#[test]
fn a_silent_stock_times_out() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let c = StockClient::new(format!("127.0.0.1:{port}").parse().unwrap(), Duration::from_millis(200));
    let t = std::time::Instant::now();
    assert!(matches!(c.call("get_setting", None), Err(StockError::Timeout)));
    assert!(t.elapsed() < Duration::from_secs(2));
    drop(l);
}
