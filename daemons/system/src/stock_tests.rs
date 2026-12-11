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

#[test]
fn a_call_matches_the_reply_of_a_32_bit_imager_that_truncates_the_id() {
    // the real imager echoes ids modulo 2^32 (unit, 2026-12-10): a call must still find its reply
    let f = FakeStock::start_imager32(default_answer());
    assert_eq!(client(f.port).call("get_setting", None).unwrap(), stock_settings());
}

#[test]
fn ids_start_under_2_pow_31() {
    let c = client(free_port());
    let id = c.issue_id();
    assert!((1..=i32::MAX as u64).contains(&id), "{id}");
}

#[test]
fn ids_wrap_back_into_range_instead_of_passing_i32_max() {
    let c = client(free_port());
    c.set_next_id(i32::MAX as u64 - 2);
    let ids: Vec<u64> = (0..6).map(|_| c.issue_id()).collect();
    for id in &ids {
        assert!((1..=i32::MAX as u64).contains(id), "{ids:?}");
    }
    assert_eq!(ids[2], i32::MAX as u64, "{ids:?}");
}

#[test]
fn concurrent_callers_never_get_an_id_out_of_range() {
    let c = client(free_port());
    c.set_next_id(i32::MAX as u64 - 1000);
    let hs: Vec<_> = (0..8)
        .map(|_| {
            let c = c.clone();
            std::thread::spawn(move || (0..1000).map(|_| c.issue_id()).collect::<Vec<u64>>())
        })
        .collect();
    for h in hs {
        for id in h.join().unwrap() {
            assert!((1..=i32::MAX as u64).contains(&id), "{id}");
        }
    }
}

#[test]
fn a_call_still_matches_after_the_ids_wrap() {
    let f = FakeStock::start_imager32(default_answer());
    let c = client(f.port);
    c.set_next_id(i32::MAX as u64);
    for _ in 0..3 {
        assert_eq!(c.call("get_setting", None).unwrap(), stock_settings());
    }
}
