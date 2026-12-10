// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::classification::{self, Classification};
use crate::state::State;
use crate::stock::StockClient;
use crate::test_support::{free_port, tmpdir};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::time::Instant;

fn cls() -> Arc<Classification> {
    Arc::new(classification::load(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/classification.json"))).unwrap())
}

fn ctx() -> Arc<Ctx> {
    Arc::new(Ctx {
        state: Arc::new(Mutex::new(State::load(&tmpdir().join("system.json")))),
        stock: StockClient::new(format!("127.0.0.1:{}", free_port()).parse().unwrap(), Duration::from_millis(100)),
        events: Broadcaster::new(),
    })
}

/// Echoes its params back as the result, and remembers the method it was called for.
struct Echo(Mutex<Vec<String>>);
impl Handler for Echo {
    fn call(&self, method: &str, params: Option<&Value>, _ctx: &Ctx) -> Reply {
        self.0.lock().unwrap().push(method.to_owned());
        match params {
            Some(p) => Reply::Ok(p.clone()),
            None => Reply::Err { code: 207, error: "fail to operate".into() },
        }
    }
}

fn answer(router: &Router, line: &str) -> Value {
    let out = router.answer_line(line.as_bytes(), &ctx());
    assert!(out.ends_with("\r\n"), "{out:?}");
    assert_eq!(out.matches('\n').count(), 1, "{out:?}");
    serde_json::from_str(out.trim_end()).unwrap()
}

fn keys(v: &Value) -> Vec<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

#[test]
fn a_refuse_method_gives_its_classification_code_and_error() {
    let v = answer(&Router::new(cls()), r#"{"method":"popen","id":5,"params":{"cmd":"x"}}"#);
    assert_eq!(keys(&v), ["jsonrpc", "Timestamp", "method", "error", "code", "id"]);
    assert_eq!((&v["method"], &v["error"], &v["code"], &v["id"]), (&json!("popen"), &json!("not supported"), &json!(210), &json!(5)));
}

#[test]
fn an_unbuilt_answer_or_write_through_method_gives_103_not_built() {
    for m in ["test_connection", "pi_get_time", "set_setting"] {
        let v = answer(&Router::new(cls()), &format!(r#"{{"method":"{m}","id":"q"}}"#));
        assert_eq!((&v["error"], &v["code"], &v["id"]), (&json!("not built"), &json!(103), &json!("q")), "{m}");
    }
}

#[test]
fn a_method_not_in_the_classification_gives_the_stock_not_found_shape() {
    let v = answer(&Router::new(cls()), r#"{"method":"no_such_method","id":9}"#);
    assert_eq!(keys(&v), ["jsonrpc", "Timestamp", "method", "error", "code", "id"]);
    assert_eq!((&v["method"], &v["error"], &v["code"], &v["id"]), (&json!("no_such_method"), &json!("method not found"), &json!(103), &json!(9)));
}

#[test]
fn a_stock_or_front_method_sent_here_gives_not_found_too() {
    for m in ["pi_reboot", "get_setting"] {
        let v = answer(&Router::new(cls()), &format!(r#"{{"method":"{m}","id":1}}"#));
        assert_eq!((&v["error"], &v["code"]), (&json!("method not found"), &json!(103)), "{m}");
    }
}

#[test]
fn a_registered_handler_answers_with_params_and_keeps_member_order() {
    let echo = Arc::new(Echo(Mutex::new(Vec::new())));
    struct Shared(Arc<Echo>);
    impl Handler for Shared {
        fn call(&self, m: &str, p: Option<&Value>, c: &Ctx) -> Reply {
            self.0.call(m, p, c)
        }
    }
    let r = Router::new(cls()).with("test_connection", Box::new(Shared(echo.clone())));
    let v = answer(&r, r#"{"method":"test_connection","id":1,"params":{"z":1,"a":2}}"#);
    assert_eq!(keys(&v), ["jsonrpc", "Timestamp", "method", "result", "code", "id"]);
    assert_eq!(keys(&v["result"]), ["z", "a"]);
    assert_eq!(v["code"], 0);
    let v = answer(&r, r#"{"method":"test_connection","id":2}"#);
    assert_eq!((&v["error"], &v["code"]), (&json!("fail to operate"), &json!(207)));
    assert_eq!(*echo.0.lock().unwrap(), ["test_connection", "test_connection"]);
}

#[test]
fn a_handler_for_a_refused_method_is_never_called() {
    let r = Router::new(cls()).with("popen", Box::new(Echo(Mutex::new(Vec::new()))));
    let v = answer(&r, r#"{"method":"popen","id":1,"params":{}}"#);
    assert_eq!(v["code"], 210);
}

#[test]
fn a_batch_gets_an_array_reply_one_element_per_request_in_order() {
    let r = Router::new(cls()).with("test", Box::new(Echo(Mutex::new(Vec::new()))));
    let v = answer(&r, r#"[{"method":"popen","id":1},{"method":"test","id":"two","params":3},{"id":3},{"method":"nope","id":4}]"#);
    let a = v.as_array().unwrap();
    assert_eq!(a.len(), 4);
    assert_eq!((&a[0]["code"], &a[0]["id"]), (&json!(210), &json!(1)));
    assert_eq!((&a[1]["result"], &a[1]["id"]), (&json!(3), &json!("two")));
    assert_eq!((&a[2]["code"], &a[2]["id"]), (&json!(100), &json!(null)));
    assert_eq!((&a[3]["code"], &a[3]["id"]), (&json!(103), &json!(4)));
    for e in a.iter().filter(|e| e.get("method").is_some()) {
        assert_eq!(keys(e)[..3], ["jsonrpc", "Timestamp", "method"]);
    }
}

#[test]
fn bad_lines_get_dispatcher_errors() {
    let r = Router::new(cls());
    assert_eq!(answer(&r, "{nope")["code"], 101);
    assert_eq!(answer(&r, r#"{"method":"x"}"#)["code"], 200);
    assert_eq!(answer(&r, "[]")["code"], 200);
}

// --- over TCP ---

struct Conn {
    w: TcpStream,
    r: BufReader<TcpStream>,
}

impl Conn {
    fn open(addr: SocketAddr) -> Conn {
        let s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        Conn { r: BufReader::new(s.try_clone().unwrap()), w: s }
    }
    fn send(&mut self, line: &str) {
        self.w.write_all(format!("{line}\r\n").as_bytes()).unwrap();
    }
    fn line(&mut self) -> String {
        let mut l = String::new();
        self.r.read_line(&mut l).unwrap();
        l
    }
}

fn server(router: Router, ready: bool) -> (Running, Arc<Ctx>, Arc<AtomicBool>) {
    let c = ctx();
    let rd = Arc::new(AtomicBool::new(ready));
    let run = spawn(bind("127.0.0.1:0").unwrap(), Arc::new(router), c.clone(), rd.clone(), Options::default()).unwrap();
    (run, c, rd)
}

#[test]
fn requests_on_one_connection_are_answered_in_order_with_crlf() {
    let (srv, _c, _) = server(Router::new(cls()).with("test", Box::new(Echo(Mutex::new(Vec::new())))), true);
    let mut c = Conn::open(srv.addr);
    c.w.write_all(b"{\"method\":\"popen\",\"id\":1}\r\n{\"method\":\"test\",\"id\":2,\"params\":\"p\"}\n{\"method\":\"nope\",\"id\":3}\r\n").unwrap();
    for (id, code) in [(1, 210), (2, 0), (3, 103)] {
        let l = c.line();
        assert!(l.ends_with("}\r\n"), "{l:?}");
        let v: Value = serde_json::from_str(l.trim_end()).unwrap();
        assert_eq!((v["id"].clone(), v["code"].clone()), (json!(id), json!(code)));
    }
}

#[test]
fn nothing_is_sent_on_connect() {
    let (srv, _c, _) = server(Router::new(cls()), true);
    let mut c = Conn::open(srv.addr);
    c.w.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    let mut buf = [0u8; 16];
    let r = c.w.read(&mut buf);
    assert!(matches!(r, Err(ref e) if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut), "{r:?}");
}

#[test]
fn broadcaster_send_reaches_every_open_connection() {
    let (srv, c, _) = server(Router::new(cls()), true);
    let mut a = Conn::open(srv.addr);
    let mut b = Conn::open(srv.addr);
    // each connection is registered once it has answered a request
    for x in [&mut a, &mut b] {
        x.send(r#"{"method":"nope","id":1}"#);
        x.line();
    }
    assert_eq!(c.events.len(), 2);
    c.events.send(json!({"Event": "Setting", "lang": "en"}));
    for x in [&mut a, &mut b] {
        let l = x.line();
        assert!(l.ends_with("}\r\n"), "{l:?}");
        let v: Value = serde_json::from_str(l.trim_end()).unwrap();
        assert_eq!(keys(&v), ["Event", "Timestamp", "lang"]);
        assert_eq!(v["Event"], "Setting");
    }
    drop(a);
    // a closed connection leaves the broadcaster
    let t = Instant::now();
    while c.events.len() != 1 {
        assert!(t.elapsed() < Duration::from_secs(3));
        c.events.send(json!({"Event": "Tick"}));
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn while_seeding_connections_are_closed_unanswered_then_served_once_ready() {
    let (srv, _c, ready) = server(Router::new(cls()), false);
    let mut c = Conn::open(srv.addr);
    let _ = c.w.write_all(b"{\"method\":\"popen\",\"id\":1}\r\n");
    let mut l = String::new();
    match c.r.read_line(&mut l) {
        Ok(0) => {}
        Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {}
        other => panic!("expected the connection closed with no reply, got {other:?} {l:?}"),
    }
    ready.store(true, Ordering::SeqCst);
    let mut c = Conn::open(srv.addr);
    c.send(r#"{"method":"popen","id":1}"#);
    assert!(c.line().contains("\"code\":210"));
}

#[test]
fn register_adds_to_the_table_a_router_is_built_from() {
    let _g = crate::test_support::REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    register("test", Box::new(Echo(Mutex::new(Vec::new()))));
    let r = Router::from_registry(cls());
    let v = answer(&r, r#"{"method":"test","id":1,"params":[1]}"#);
    assert_eq!(v["result"], json!([1]));
}
