// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::protocol::Request;
use serde_json::json;
use std::sync::Mutex;

struct Fixed(Result<Success, Failure>);
impl Handler for Fixed {
    fn call(&self, _req: &Request, _hub: &Hub) -> Result<Success, Failure> {
        match &self.0 {
            Ok(_) => Ok(Success::new("0")),
            Err((c, t)) => Err((*c, t.clone())),
        }
    }
}

fn req(method: &str, params: serde_json::Value) -> Request {
    Request { method: method.into(), params, id: json!(1) }
}

#[test]
fn each_request_is_logged_as_method_and_code_only_never_its_parameters() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = seen.clone();
    let ok = Traced::new(Arc::new(Fixed(Ok(Success::new("0")))), move |l| s.lock().unwrap().push(l));
    ok.call(&req("scope_goto", json!({"ra": 12.3456, "dec": -45.6789})), &Hub::default()).unwrap();
    let s = seen.clone();
    let bad = Traced::new(Arc::new(Fixed(Err((207, "fail to operate".into())))), move |l| s.lock().unwrap().push(l));
    bad.call(&req("scope_sync", json!([1.2345, 6.789])), &Hub::default()).unwrap_err();
    assert_eq!(*seen.lock().unwrap(), vec!["scope_goto -> 0".to_string(), "scope_sync -> 207".to_string()]);
}

#[test]
fn a_poll_that_succeeded_is_not_logged_so_it_cannot_crowd_out_the_lines_that_matter() {
    // the journal takes 40 lines in 30 s from this daemon; the front polls several times a second through a slew (D80)
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = seen.clone();
    let ok = Traced::new(Arc::new(Fixed(Ok(Success::new("0")))), move |l| s.lock().unwrap().push(l));
    for m in ["scope_is_moving", "scope_get_ra_dec", "scope_get_equ_coord", "test_connection", "scope_goto"] {
        ok.call(&req(m, json!(null)), &Hub::default()).unwrap();
    }
    let s = seen.clone();
    let bad = Traced::new(Arc::new(Fixed(Err((207, "fail to operate".into())))), move |l| s.lock().unwrap().push(l));
    bad.call(&req("scope_is_moving", json!(null)), &Hub::default()).unwrap_err();
    assert_eq!(*seen.lock().unwrap(), vec!["scope_goto -> 0".to_string(), "scope_is_moving -> 207".to_string()]);
}
