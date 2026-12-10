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
