// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;

/// A dispatch on loopback sockets: a stock peer it writes to, and a listening freestar-system.
struct Rig {
    d: Dispatch,
    stock: TcpStream,
    _system: TcpListener,
}

impl Rig {
    /// The next line the dispatch wrote to stock, without its CRLF.
    fn stock_line(&self) -> String {
        use std::io::BufRead;
        self.stock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut line = String::new();
        std::io::BufReader::new(&self.stock).read_line(&mut line).unwrap();
        line.trim_end().to_owned()
    }

    /// Asserts the dispatch wrote nothing to stock (within a short wait).
    fn stock_silent(&self) {
        use std::io::Read;
        self.stock.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let mut buf = [0u8; 256];
        match (&self.stock).read(&mut buf) {
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Ok(n) => panic!("stock received {:?}", String::from_utf8_lossy(&buf[..n])),
            Err(e) => panic!("stock read: {e}"),
        }
    }
}

/// A dispatch whose freestar-system address refuses connections.
fn rig_down() -> Rig {
    let r = rig();
    let gone = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap();
    let d = Dispatch::new(r.d.lock().stock.try_clone().unwrap(), r.d.routes.clone(), gone, "test".into(), Duration::from_secs(10));
    Rig { d, ..r }
}

fn rig() -> Rig {
    let routes = Routes::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../system/classification.json"), &[]);
    let sl = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let stock_w = TcpStream::connect(sl.local_addr().unwrap()).unwrap();
    let (stock, _) = sl.accept().unwrap();
    let system = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let d = Dispatch::new(stock_w, Arc::new(routes), system.local_addr().unwrap(), "test".into(), Duration::from_secs(10));
    Rig { d, stock, _system: system }
}

fn delivered(acts: &[Act]) -> Vec<&str> {
    acts.iter().filter_map(|a| if let Act::Deliver(l) = a { Some(l.as_str()) } else { None }).collect()
}

/// A daemon that was seeding or restarting is tried again later, not given up on for the whole session.
#[test]
fn a_lost_system_daemon_is_tried_again_after_a_while() {
    let r = rig();
    let d = Dispatch::new(r.stock.try_clone().unwrap(), r.d.routes.clone(), r._system.local_addr().unwrap(), "test".into(), Duration::from_millis(200));
    let connects = |id: u64| d.request(&format!(r#"{{"id":{id},"method":"pi_get_time"}}"#)).iter().any(|a| matches!(a, Act::SystemReader(_)));
    assert!(connects(1));
    d.system_lost("test");
    assert!(!connects(2), "tried again at once");
    std::thread::sleep(Duration::from_millis(300));
    assert!(connects(3), "never tried again");
}

const REPLY_10: &str = r#"{"jsonrpc":"2.0","method":"pi_get_time","result":{},"code":0,"id":10}"#;

#[test]
fn a_reply_read_before_the_loss_but_handled_after_it_is_dropped() {
    let r = rig();
    let acts = r.d.request(r#"{"id":10,"method":"pi_get_time"}"#);
    assert!(acts.iter().any(|a| matches!(a, Act::SystemReader(_))));
    // the system reader has the reply in hand when freestar-system is lost (a timeout, say): the request is resent to
    // stock, whose reply the client will get, so this one must not reach the client as well
    r.d.system_lost("test");
    assert!(delivered(&r.d.system_line(REPLY_10)).is_empty());
}

#[test]
fn a_reply_to_an_id_never_sent_is_dropped_and_events_pass() {
    let r = rig();
    r.d.request(r#"{"id":10,"method":"pi_get_time"}"#);
    assert!(delivered(&r.d.system_line(r#"{"jsonrpc":"2.0","method":"pi_get_time","result":{},"code":0,"id":99}"#)).is_empty());
    let event = r#"{"Event":"Setting","Timestamp":"1.000000001"}"#;
    assert_eq!(delivered(&r.d.system_line(event)), [event]);
    assert_eq!(delivered(&r.d.system_line(REPLY_10)), [REPLY_10]);
    // answered once: a second reply with the same id is not awaited
    assert!(delivered(&r.d.system_line(REPLY_10)).is_empty());
}

#[test]
fn batch_replies_are_delivered_whole_or_per_element() {
    let r = rig();
    r.d.request(r#"[{"id":1,"method":"pi_get_time"},{"id":2,"method":"test"}]"#);
    let whole = r#"[{"method":"pi_get_time","code":0,"id":1},{"method":"test","code":0,"id":2}]"#;
    assert_eq!(delivered(&r.d.system_line(whole)), [whole]);
    assert!(delivered(&r.d.system_line(whole)).is_empty());
    r.d.request(r#"[{"id":3,"method":"pi_get_time"},{"id":4,"method":"test"}]"#);
    let (a, b) = (r#"{"method":"pi_get_time","code":0,"id":3}"#, r#"{"method":"test","code":0,"id":4}"#);
    assert_eq!(delivered(&r.d.system_line(b)), [b]);
    assert_eq!(delivered(&r.d.system_line(a)), [a]);
}

#[test]
fn nothing_is_delivered_once_freestar_system_is_down() {
    let r = rig();
    r.d.request(r#"{"id":10,"method":"pi_get_time"}"#);
    r.d.system_lost("test");
    assert!(delivered(&r.d.system_line(r#"{"Event":"Setting","Timestamp":"1.000000001"}"#)).is_empty());
}

#[test]
fn two_requests_with_one_id_get_both_replies() {
    let r = rig();
    r.d.request(r#"{"id":10,"method":"pi_get_time"}"#);
    r.d.request(r#"{"id":10,"method":"pi_get_time"}"#);
    assert_eq!(delivered(&r.d.system_line(REPLY_10)), [REPLY_10]);
    assert_eq!(delivered(&r.d.system_line(REPLY_10)), [REPLY_10]);
    assert!(delivered(&r.d.system_line(REPLY_10)).is_empty());
}

#[test]
fn the_unanswered_one_of_two_same_id_requests_is_resent_on_loss() {
    let r = rig();
    r.d.request(r#"{"id":10,"method":"pi_get_time"}"#);
    r.d.request(r#"{"id":10,"method":"test"}"#);
    assert_eq!(delivered(&r.d.system_line(REPLY_10)), [REPLY_10]);
    r.d.system_lost("test");
    assert_eq!(r.stock_line(), r#"{"id":10,"method":"test"}"#);
}

#[test]
fn a_batch_with_duplicate_ids_gets_its_replies() {
    let r = rig();
    r.d.request(r#"[{"id":1,"method":"pi_get_time"},{"id":1,"method":"test"}]"#);
    let whole = r#"[{"method":"pi_get_time","code":0,"id":1},{"method":"test","code":0,"id":1}]"#;
    assert_eq!(delivered(&r.d.system_line(whole)), [whole]);
    assert!(delivered(&r.d.system_line(whole)).is_empty());
    r.d.request(r#"[{"id":2,"method":"pi_get_time"},{"id":2,"method":"test"}]"#);
    let (a, b) = (r#"{"method":"pi_get_time","code":0,"id":2}"#, r#"{"method":"test","code":0,"id":2}"#);
    assert_eq!(delivered(&r.d.system_line(a)), [a]);
    assert_eq!(delivered(&r.d.system_line(b)), [b]);
    assert!(delivered(&r.d.system_line(b)).is_empty());
}

fn reply(line: &str) -> Value {
    serde_json::from_str(line).unwrap()
}

#[test]
fn a_refuse_request_is_answered_locally_when_freestar_system_is_down() {
    let r = rig_down();
    let acts = r.d.request(r#"{"id":5,"method":"popen","params":{"cmd":"id"}}"#);
    let lines = delivered(&acts);
    assert_eq!(lines.len(), 1);
    let v = reply(lines[0]);
    assert_eq!((v["method"].clone(), v["code"].clone(), v["error"].clone(), v["id"].clone()),
        (serde_json::json!("popen"), serde_json::json!(210), serde_json::json!("not supported"), serde_json::json!(5)));
    r.stock_silent();
}

#[test]
fn a_mixed_batch_with_a_refuse_element_never_reaches_stock() {
    let r = rig();
    let acts = r.d.request(r#"[{"id":1,"method":"get_device_state"},{"id":2,"method":"popen","params":{"cmd":"id"}}]"#);
    let lines = delivered(&acts);
    assert_eq!(lines.len(), 1);
    let v = reply(lines[0]);
    let codes: Vec<_> = v.as_array().unwrap().iter().map(|e| e["code"].clone()).collect();
    assert_eq!(codes, [serde_json::json!(103), serde_json::json!(210)]);
    r.stock_silent();
    // nothing was left owing: a stock line is not taken here
    assert!(r.d.stock_line(r#"{"id":2,"method":"popen","code":0}"#).is_none());
}

#[test]
fn a_refuse_request_goes_to_freestar_system_while_it_is_up() {
    let r = rig();
    let acts = r.d.request(r#"{"id":5,"method":"popen","params":{"cmd":"id"}}"#);
    assert!(acts.iter().any(|a| matches!(a, Act::SystemReader(_))));
    assert!(delivered(&acts).is_empty());
    let (s, _) = r._system.accept().unwrap();
    s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(&s), &mut line).unwrap();
    assert_eq!(line.trim_end(), r#"{"id":5,"method":"popen","params":{"cmd":"id"}}"#);
    r.stock_silent();
}

#[test]
fn an_inflight_refuse_request_is_answered_locally_on_loss_not_resent() {
    let r = rig();
    r.d.request(r#"{"id":5,"method":"popen","params":{"cmd":"id"}}"#);
    r.d.request(r#"{"id":6,"method":"pi_get_time"}"#);
    let acts = r.d.system_lost("test");
    let lines = delivered(&acts);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let v = reply(lines[0]);
    assert_eq!((v["code"].clone(), v["id"].clone()), (serde_json::json!(210), serde_json::json!(5)));
    // the answer method is resent to stock as before; the refuse one is not
    assert_eq!(r.stock_line(), r#"{"id":6,"method":"pi_get_time"}"#);
    r.stock_silent();
}

#[test]
fn a_refuse_request_past_the_inflight_limit_is_answered_locally() {
    let r = rig();
    for i in 0..MAX_INFLIGHT {
        r.d.request(&format!(r#"{{"id":{},"method":"pi_get_time"}}"#, 100 + i));
    }
    let acts = r.d.request(r#"{"id":5,"method":"popen","params":{"cmd":"id"}}"#);
    let lines = delivered(&acts);
    assert_eq!(lines.len(), 1);
    assert_eq!(reply(lines[0])["code"], 210);
    r.stock_silent();
}

#[test]
fn a_held_request_is_released_only_after_stocks_rejection_is_delivered() {
    let r = rig();
    // a write-through (stock first), then a System-bound request with the same id, held behind it
    r.d.request(r#"{"id":7,"method":"set_setting","params":{"lang":"en"}}"#);
    assert_eq!(r.stock_line(), r#"{"id":7,"method":"set_setting","params":{"lang":"en"}}"#);
    assert!(r.d.request(r#"{"id":7,"method":"pi_get_time"}"#).is_empty());
    let reject = r#"{"jsonrpc":"2.0","method":"set_setting","error":"invalid value","code":209,"id":7}"#;
    let acts = r.d.stock_line(reject).expect("taken");
    // stock's error first; the held request goes on only once it has reached the client
    assert_eq!(acts.len(), 2);
    assert!(matches!(&acts[0], Act::Deliver(l) if l == reject));
    assert!(matches!(acts[1], Act::Release));
    assert_eq!(r.d.lock().held.len(), 1);
    r.d.release();
    assert!(r.d.lock().held.is_empty());
}

#[test]
fn a_held_request_waits_for_the_delivery_when_stock_accepts_but_system_is_down() {
    let r = rig();
    r.d.request(r#"{"id":7,"method":"set_setting","params":{"lang":"en"}}"#);
    assert!(r.d.request(r#"{"id":7,"method":"pi_get_time"}"#).is_empty());
    r.d.system_lost("test");
    let ok = r#"{"jsonrpc":"2.0","method":"set_setting","result":0,"code":0,"id":7}"#;
    let acts = r.d.stock_line(ok).expect("taken");
    assert_eq!(acts.len(), 2);
    assert!(matches!(&acts[0], Act::Deliver(l) if l == ok));
    assert!(matches!(acts[1], Act::Release));
    assert_eq!(r.d.lock().held.len(), 1);
}

#[test]
fn unparsable_text_never_reaches_stock() {
    let deep = format!(r#"{{"id":1,"method":"popen","params":{}1{}}}"#, "[".repeat(129), "]".repeat(129));
    assert!(serde_json::from_str::<Value>(&deep).is_err(), "past serde_json's depth limit");
    for text in [deep.as_str(), r#"{"id":1,"method":"popen","params":{"cmd":"id"}"#, "not json"] {
        for r in [rig(), rig_down()] {
            let acts = r.d.request(text);
            assert!(delivered(&acts).is_empty(), "{text}");
            r.stock_silent();
        }
    }
}

#[test]
fn a_request_nested_ten_deep_reaches_stock() {
    let r = rig_down();
    let text = format!(r#"{{"id":7,"method":"get_device_state","params":{}1{}}}"#, "[".repeat(10), "]".repeat(10));
    r.d.request(&text);
    assert_eq!(r.stock_line(), text);
}

#[test]
fn a_client_id_past_2_pow_32_matches_stocks_reply_which_echoes_it_modulo_2_pow_32() {
    let r = rig();
    // stock keeps ids in 32 bits: 4294967299 comes back as 3
    r.d.request(r#"{"id":4294967299,"method":"set_setting","params":{"lang":"en"}}"#);
    assert_eq!(r.stock_line(), r#"{"id":4294967299,"method":"set_setting","params":{"lang":"en"}}"#);
    let reject = r#"{"jsonrpc":"2.0","method":"set_setting","error":"invalid value","code":209,"id":3}"#;
    let acts = r.d.stock_line(reject).expect("stock's reply is matched to the request");
    assert!(matches!(&acts[0], Act::Deliver(l) if l == reject), "stock's rejection reaches the client");
    assert!(r.d.lock().pending.is_empty(), "the write-through is settled, not left to time out");
}
