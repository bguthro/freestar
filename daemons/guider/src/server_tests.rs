// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::io::{BufRead, BufReader};

struct Echo;
impl Handler for Echo {
    fn call(&self, req: &Request, hub: &Hub) -> Result<Success, Failure> {
        match req.method.as_str() {
            "ping" => Ok(Success::new("0")),
            "shout" => {
                hub.broadcast(&protocol::event_value(&serde_json::json!({"Event": "Shout"})));
                Ok(Success::new("0"))
            }
            _ => Err((103, "method not found".into())),
        }
    }
}

fn start(opts: Options) -> (Running, Arc<Hub>) {
    let hub = Hub::new();
    let l = bind("127.0.0.1:0").unwrap();
    (spawn(l, Arc::new(Echo), hub.clone(), opts).unwrap(), hub)
}

fn client(addr: SocketAddr) -> (TcpStream, BufReader<TcpStream>) {
    let s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let r = BufReader::new(s.try_clone().unwrap());
    (s, r)
}

fn line(r: &mut BufReader<TcpStream>) -> String {
    let mut s = String::new();
    r.read_line(&mut s).unwrap();
    s
}

#[test]
fn replies_to_partial_and_pipelined_requests_in_order() {
    let (srv, _h) = start(Options::default());
    let (mut w, mut r) = client(srv.addr);
    w.write_all(b"{\"id\":1,\"method\":\"pi").unwrap();
    std::thread::sleep(Duration::from_millis(50));
    w.write_all(b"ng\"}\n{\"id\":2,\"method\":\"nope\"}\r\n{\"id\":3,\"method\":\"ping\"}\n").unwrap();
    assert!(line(&mut r).contains("\"result\":0,\"code\":0,\"id\":1"));
    assert!(line(&mut r).contains("\"code\":103,\"id\":2"));
    assert!(line(&mut r).contains("\"id\":3"));
}

#[test]
fn bad_lines_get_dispatcher_errors_and_the_connection_survives() {
    let (srv, _h) = start(Options::default());
    let (mut w, mut r) = client(srv.addr);
    w.write_all(b"this is not json\n{\"method\":\"ping\"}\n{\"id\":1,\"method\":\"ping\"}\n").unwrap();
    assert!(line(&mut r).contains("\"code\":101"));
    assert!(line(&mut r).contains("\"code\":200"));
    assert!(line(&mut r).contains("\"code\":0,\"id\":1"));
}

#[test]
fn an_oversize_line_is_answered_with_a_parse_failure() {
    let (srv, _h) = start(Options::default());
    let (mut w, mut r) = client(srv.addr);
    let mut big = vec![b'a'; protocol::MAX_LINE + 100];
    big.push(b'\n');
    big.extend_from_slice(b"{\"id\":5,\"method\":\"ping\"}\n");
    w.write_all(&big).unwrap();
    assert!(line(&mut r).contains("\"code\":101"));
    assert!(line(&mut r).contains("\"id\":5"));
}

#[test]
fn a_client_that_leaves_before_the_reply_does_not_hurt_the_server() {
    let (srv, hub) = start(Options::default());
    {
        let (mut w, _r) = client(srv.addr);
        w.write_all(b"{\"id\":1,\"method\":\"ping\"}\n").unwrap();
    }
    std::thread::sleep(Duration::from_millis(100));
    let (mut w, mut r) = client(srv.addr);
    w.write_all(b"{\"id\":2,\"method\":\"ping\"}\n").unwrap();
    assert!(line(&mut r).contains("\"id\":2"));
    drop((w, r));
    for _ in 0..50 {
        if hub.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(hub.is_empty());
}

#[test]
fn events_reach_every_connection_but_replies_only_the_asker() {
    let (srv, _h) = start(Options::default());
    let (mut w1, mut r1) = client(srv.addr);
    let (_w2, mut r2) = client(srv.addr);
    std::thread::sleep(Duration::from_millis(100));
    w1.write_all(b"{\"id\":1,\"method\":\"shout\"}\n").unwrap();
    assert!(line(&mut r1).contains("\"Event\":\"Shout\""));
    assert!(line(&mut r1).contains("\"id\":1"));
    let ev = line(&mut r2);
    assert!(ev.contains("\"Event\":\"Shout\"") && !ev.contains("jsonrpc"));
    r2.get_ref().set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let mut extra = String::new();
    assert!(r2.read_line(&mut extra).is_err() || extra.is_empty());
}

#[test]
fn connections_over_the_cap_are_closed() {
    let (srv, _h) = start(Options { max_connections: 2, ..Options::default() });
    let keep: Vec<_> = (0..2).map(|_| client(srv.addr)).collect();
    std::thread::sleep(Duration::from_millis(100));
    let (mut w, mut r) = client(srv.addr);
    let _ = w.write_all(b"{\"id\":1,\"method\":\"ping\"}\n");
    let mut s = String::new();
    assert!(r.read_line(&mut s).map(|n| n == 0).unwrap_or(true));
    drop(keep);
}

#[test]
fn a_non_loopback_policy_closes_idle_connections() {
    let (srv, _h) = start(Options { idle: Duration::from_millis(150), loopback_exempt: false, ..Options::default() });
    let (_w, mut r) = client(srv.addr);
    let mut s = String::new();
    assert_eq!(r.read_line(&mut s).unwrap(), 0);
}

#[test]
fn a_few_connection_slots_are_kept_for_the_machine_itself() {
    // review R26: sixteen slow peers on the LAN took every slot, and the front's own abort or park connection was closed at accept
    assert!(!admit(12, 16, 4, false), "the LAN may not take the last slots");
    assert!(admit(11, 16, 4, false));
    assert!(admit(12, 16, 4, true), "loopback may");
    assert!(admit(15, 16, 4, true));
    assert!(!admit(16, 16, 4, true), "and nobody past the cap");
    assert!(admit(0, 2, 4, false), "a small cap keeps no reserve beyond its size");
}

