// SPDX-License-Identifier: GPL-3.0-or-later
//! The front on an ephemeral port in front of a fake imager, driven by a client that signs with the throwaway test key.
use base64::Engine;
use freestar_front::config::Config;
use freestar_front::net::{serve_with, ServeOptions, MAX_LINE};
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use rsa::{Oaep, RsaPrivateKey};
use seestar_crypto::{Role, Session};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// throwaway test keypair, not ZWO's
const TEST_PRIVATE: &str = include_str!("../../seestar-crypto/src/testdata/signed-test-key.pem");
const TEST_PUBLIC: &str = include_str!("../../seestar-crypto/src/testdata/signed-test-key.pub.pem");
const WAIT: Duration = Duration::from_secs(5);
/// A short receive-idle time, so the idle tests run fast.
const IDLE: Duration = Duration::from_millis(300);
/// For tests that must stay open: room for a loaded machine between two sends.
const IDLE_KEPT: Duration = Duration::from_secs(1);

/// A stand-in for the imager: answers each request line `{"jsonrpc","method","id","code":0,"result":"echo:<method>"}`
/// (method `slow` after 2 s; a line it cannot parse is logged as `stock:<unparsable>` and not answered), keeps a write handle per connection so a test can push events, and reports each EOF.
/// A request whose first string param is `"reject"` gets code 209 (`"reject_late"`: after 800 ms), and `"slow"` (500 ms)
/// or `"late"` (800 ms) is answered from another thread, so replies to later requests can overtake it. Each request's method is logged as `stock:<method>`.
struct FakeUpstream {
    addr: SocketAddr,
    conns: Arc<Mutex<Vec<TcpStream>>>,
    closed: Receiver<()>,
    log: Log,
}

/// What the fakes received, in order: `stock:<method>` or `system:<method>`.
type Log = Arc<Mutex<Vec<String>>>;

impl FakeUpstream {
    fn start() -> FakeUpstream {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = l.local_addr().unwrap();
        let conns = Arc::new(Mutex::new(Vec::new()));
        let log = Log::default();
        let (tx, closed) = channel();
        let (c, lg) = (conns.clone(), log.clone());
        std::thread::spawn(move || {
            for s in l.incoming() {
                let s = s.unwrap();
                c.lock().unwrap().push(s.try_clone().unwrap());
                let tx: Sender<()> = tx.clone();
                let lg = lg.clone();
                std::thread::spawn(move || echo(s, tx, lg));
            }
        });
        FakeUpstream { addr, conns, closed, log }
    }

    /// The `n`th connection the front opened, once it has been accepted.
    fn conn(&self, n: usize) -> TcpStream {
        let t0 = Instant::now();
        loop {
            if let Some(s) = self.conns.lock().unwrap().get(n) {
                return s.try_clone().unwrap();
            }
            assert!(t0.elapsed() < WAIT, "the front never opened upstream connection {n}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn echo(s: TcpStream, closed: Sender<()>, log: Log) {
    let w = Arc::new(Mutex::new(s.try_clone().unwrap()));
    for line in BufReader::new(s).lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            // logged unanswered, so a test sees anything unparsable the front let through
            log.lock().unwrap().push("stock:<unparsable>".into());
            continue;
        };
        let method = v["method"].as_str().unwrap_or_default().to_owned();
        log.lock().unwrap().push(format!("stock:{method}"));
        if method == "slow" {
            std::thread::sleep(Duration::from_secs(2));
        }
        let mut reply = json!({"jsonrpc": "2.0", "method": method, "id": v["id"], "code": 0, "result": format!("echo:{method}")});
        if method == "get_view_state" {
            reply["result"] = json!({"Compass": {"x": 1}, "View": {"state": "stock"}, "Stack": {"state": "stock"}});
        }
        if method == "get_setting" {
            reply["result"] = json!({"lang": "en", "isp_range_exp_us_scenery": [30, 1000000]});
        }
        let mode = v["params"].as_object().and_then(|p| p.values().find_map(Value::as_str)).unwrap_or_default();
        let reject = json!({"jsonrpc": "2.0", "method": method, "error": "invalid value", "code": 209, "id": v["id"]});
        let delay = match mode {
            "reject" => {
                reply = reject;
                None
            }
            "reject_late" => {
                reply = reject;
                Some(Duration::from_millis(800))
            }
            "slow" => Some(Duration::from_millis(500)),
            "late" => Some(Duration::from_millis(800)),
            _ => None,
        };
        let w = w.clone();
        let send = move || w.lock().unwrap().write_all(format!("{reply}\r\n").as_bytes()).is_ok();
        match delay {
            Some(d) => {
                std::thread::spawn(move || {
                    std::thread::sleep(d);
                    send()
                });
            }
            None if !send() => break,
            None => {}
        }
    }
    let _ = closed.send(());
}

/// A stand-in for `freestar-system`: answers `{"jsonrpc","method","id","code":0,"result":"system:<method>"}`, logs each
/// request as `system:<method>`, drops the connection without a reply on `need_reboot`, and answers a request with
/// `params.lang` of `"sysslow"` after 500 ms from another thread, never answers (nor closes on) `"sysnever"`, and on
/// `"sysextra"` first sends a reply to id 999, which it was never sent.
fn fake_system(log: Log) -> SocketAddr {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let s = s.unwrap();
            let log = log.clone();
            std::thread::spawn(move || {
                let w = Arc::new(Mutex::new(s.try_clone().unwrap()));
                for line in BufReader::new(s).lines() {
                    let Ok(line) = line else { break };
                    let v: Value = serde_json::from_str(&line).unwrap();
                    let method = v["method"].as_str().unwrap_or_default().to_owned();
                    log.lock().unwrap().push(format!("system:{method}"));
                    if method == "need_reboot" {
                        let _ = w.lock().unwrap().shutdown(std::net::Shutdown::Both);
                        break;
                    }
                    let reply = json!({"jsonrpc": "2.0", "method": method, "id": v["id"], "code": 0, "result": format!("system:{method}")});
                    if v["params"]["lang"] == "sysextra" {
                        let stray = json!({"jsonrpc": "2.0", "method": method, "id": 999, "code": 0, "result": "stray"});
                        let _ = w.lock().unwrap().write_all(format!("{stray}\r\n").as_bytes());
                    }
                    let w = w.clone();
                    let send = move || w.lock().unwrap().write_all(format!("{reply}\r\n").as_bytes()).is_ok();
                    if v["params"]["lang"] == "sysnever" {
                        continue;
                    }
                    if v["params"]["lang"] == "sysslow" {
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(500));
                            send()
                        });
                    } else if !send() {
                        break;
                    }
                }
            });
        }
    });
    addr
}

/// The front with routing: the repository's classification, `system` as freestar-system.
fn routed_front(upstream: SocketAddr, system: SocketAddr, opts: ServeOptions) -> SocketAddr {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = l.local_addr().unwrap();
    let classification = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../system/classification.json");
    let cfg = Config { listen_port: addr.port(), upstream, system, classification, ..Default::default() };
    let key = Arc::new(seestar_crypto::parse_public_key(TEST_PUBLIC).unwrap());
    std::thread::spawn(move || serve_with(l, cfg, key, opts));
    addr
}

/// The log entries that mention `method`.
fn received(log: &Log, method: &str) -> Vec<String> {
    log.lock().unwrap().iter().filter(|e| e.ends_with(&format!(":{method}"))).cloned().collect()
}

fn front_with(upstream: SocketAddr, opts: ServeOptions) -> SocketAddr {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = l.local_addr().unwrap();
    let cfg = Config { listen_port: addr.port(), upstream, public_key: None, max_clients: 2, ..Default::default() };
    let key = Arc::new(seestar_crypto::parse_public_key(TEST_PUBLIC).unwrap());
    std::thread::spawn(move || serve_with(l, cfg, key, opts));
    addr
}

fn front(upstream: SocketAddr) -> SocketAddr {
    front_with(upstream, ServeOptions::default())
}

struct Client {
    r: BufReader<TcpStream>,
    w: TcpStream,
}

impl Client {
    fn connect(addr: SocketAddr) -> Client {
        let s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(WAIT)).unwrap();
        Client { w: s.try_clone().unwrap(), r: BufReader::new(s) }
    }

    fn send(&mut self, line: &str) {
        self.w.write_all(format!("{line}\r\n").as_bytes()).unwrap();
    }

    /// The next line, without its CRLF; panics on EOF or timeout.
    fn recv(&mut self) -> String {
        let mut line = String::new();
        let n = self.r.read_line(&mut line).expect("no line before the timeout");
        assert!(n > 0, "the front closed the connection");
        line.trim_end_matches(['\r', '\n']).to_owned()
    }

    /// Waits for the front to close the connection (EOF or reset); panics if a line or the timeout comes first.
    fn expect_closed(&mut self) {
        let mut buf = [0u8; 4096];
        match self.r.read(&mut buf) {
            Ok(0) => {}
            Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
            Ok(n) => panic!("expected close, got {n} bytes: {:?}", String::from_utf8_lossy(&buf[..n])),
            Err(e) => panic!("expected close, got {e}"),
        }
    }

    /// `get_verify_str` answered by the front itself: proves the connection is alive and relayed.
    fn ping(&mut self) {
        self.send(r#"{"id":1,"method":"get_verify_str"}"#);
        let r = self.recv_reply();
        assert_eq!(r["code"], 0, "{r}");
    }

    /// The next plain line that is not an event.
    fn recv_reply(&mut self) -> Value {
        loop {
            let v: Value = serde_json::from_str(&self.recv()).unwrap();
            if v.get("Event").is_none() {
                return v;
            }
        }
    }

    /// The signed handshake; returns the client side of the rpc1 session.
    fn handshake(&mut self) -> Session {
        self.send(r#"{"id":1,"method":"get_verify_str"}"#);
        let r = self.recv_reply();
        let challenge = r["result"]["str"].as_str().unwrap().to_owned();
        let private = RsaPrivateKey::from_pkcs8_pem(TEST_PRIVATE).unwrap();
        let sig = SigningKey::<sha1::Sha1>::new(private.clone()).sign(challenge.as_bytes());
        let sign = base64::engine::general_purpose::STANDARD.encode(sig.to_bytes());
        self.send(&json!({"id": 2, "method": "verify_client", "params": {"sign": sign, "data": challenge}}).to_string());
        let r = self.recv_reply();
        assert_eq!(r["code"], 0, "{r}");
        let data = r["result"]["key_envelope"]["data"].as_str().unwrap();
        let data = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
        let label = format!("seestar-rpc-envelope-v1:{challenge}");
        let secret = private.decrypt(Oaep::new_with_label::<sha2::Sha256, _>(label), &data).unwrap();
        Session::new(&secret.try_into().unwrap(), Role::Client)
    }

    /// A sealed request and its sealed reply, opened.
    fn call(&mut self, s: &mut Session, id: u64, method: &str) -> Value {
        self.call_with(s, json!({"id": id, "method": method}))
    }

    fn call_with(&mut self, s: &mut Session, req: Value) -> Value {
        self.send(&s.seal(&req.to_string()).unwrap());
        self.recv_sealed(s)
    }

    /// The next sealed line, opened, if one arrives within `wait`.
    fn try_recv_sealed(&mut self, s: &mut Session, wait: Duration) -> Option<Value> {
        self.w.set_read_timeout(Some(wait)).unwrap();
        let mut line = String::new();
        let got = match self.r.read_line(&mut line) {
            Ok(n) if n > 0 => Some(serde_json::from_str(&s.open(line.trim_end_matches(['\r', '\n'])).unwrap()).unwrap()),
            _ => None,
        };
        self.w.set_read_timeout(Some(WAIT)).unwrap();
        got
    }

    /// The next line, which must be sealed, opened.
    fn recv_sealed(&mut self, s: &mut Session) -> Value {
        let line = self.recv();
        assert!(line.starts_with("rpc1:"), "reply not sealed: {line}");
        serde_json::from_str(&s.open(&line).unwrap()).unwrap()
    }
}

#[test]
fn handshake_then_encrypted_round_trip() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(front(up.addr));
    let mut s = c.handshake();
    let r = c.call(&mut s, 10, "get_device_state");
    assert_eq!(r["id"], 10);
    assert_eq!(r["result"], "echo:get_device_state");
    let r = c.call(&mut s, 11, "scope_get_equ_coord");
    assert_eq!(r["result"], "echo:scope_get_equ_coord");
}

#[test]
fn events_from_upstream_reach_the_client_sealed() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(front(up.addr));
    let mut s = c.handshake();
    let event = r#"{"Event":"PiStatus","Timestamp":"12.000000001","temp":31.5}"#;
    up.conn(0).write_all(format!("{event}\r\n").as_bytes()).unwrap();
    let line = c.recv();
    assert!(line.starts_with("rpc1:"), "event not sealed: {line}");
    assert_eq!(s.open(&line).unwrap(), event);
}

#[test]
fn unverified_client_gets_events_plain_but_not_the_version_greeting() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(front(up.addr));
    c.ping();
    let mut w = up.conn(0);
    let version = r#"{"Event":"Version","Timestamp":"11.000000001","is_verified":true}"#;
    let event = r#"{"Event":"PiStatus","Timestamp":"12.000000001","temp":31.5}"#;
    w.write_all(format!("{version}\r\n{event}\r\n").as_bytes()).unwrap();
    assert_eq!(c.recv(), event);
}

#[test]
fn third_client_gets_the_alert_and_is_closed() {
    let up = FakeUpstream::start();
    let addr = front(up.addr);
    let mut a = Client::connect(addr);
    let mut b = Client::connect(addr);
    a.ping();
    b.ping();
    let mut c = Client::connect(addr);
    let alert: Value = serde_json::from_str(&c.recv()).unwrap();
    assert_eq!(alert["Event"], "Alert");
    assert_eq!(alert["code"], 429);
    assert_eq!(alert["Msg"], "Exceed the maximum number of connections");
    c.expect_closed();
    // the first two are untouched
    a.ping();
    b.ping();
    // a slot comes back once a client has gone
    drop(a);
    let t0 = Instant::now();
    loop {
        // the probe speaks first, as the app does: refused, it must still read the Alert before it retries
        let mut d = Client::connect(addr);
        d.send(r#"{"id":1,"method":"get_verify_str"}"#);
        let r: Value = serde_json::from_str(&d.recv()).unwrap();
        if r.get("Event").is_none() {
            assert_eq!(r["code"], 0, "{r}");
            break;
        }
        assert_eq!(r["Msg"], "Exceed the maximum number of connections");
        assert!(t0.elapsed() < WAIT, "the slot was never released");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn refused_client_that_spoke_first_still_reads_the_alert() {
    let up = FakeUpstream::start();
    let addr = front(up.addr);
    let mut a = Client::connect(addr);
    let mut b = Client::connect(addr);
    a.ping();
    b.ping();
    for _ in 0..5 {
        let mut c = Client::connect(addr);
        c.send(r#"{"id":1,"method":"get_verify_str"}"#);
        // let the front refuse and close before we read, so a reset (rather than a FIN) would win the race
        std::thread::sleep(Duration::from_millis(200));
        let alert: Value = serde_json::from_str(&c.recv()).unwrap();
        assert_eq!(alert["code"], 429);
        assert_eq!(alert["Msg"], "Exceed the maximum number of connections");
        // the front still reads (and drops) what the client sends, so the socket ends with a FIN, not a reset: on
        // Linux a reset can discard the Alert before the client reads it; on macOS it shows up as a failed write
        c.w.write_all(b"{\"id\":2,\"method\":\"test_connection\"}\r\n").expect("the front reset the refused client");
        std::thread::sleep(Duration::from_millis(50));
        let mut buf = [0u8; 64];
        match c.r.read(&mut buf) {
            Ok(0) => {}
            other => panic!("expected a clean EOF after the Alert, got {other:?}"),
        }
    }
}

#[test]
fn unverified_client_is_closed_after_idle() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(front_with(up.addr, ServeOptions { idle: IDLE, ..Default::default() }));
    // lines keep it open past the idle time
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(150));
        c.ping();
    }
    let t0 = Instant::now();
    c.expect_closed();
    let quiet = t0.elapsed();
    assert!(quiet >= Duration::from_millis(250), "closed after only {quiet:?} of silence");
    assert!(quiet < Duration::from_secs(2), "closed only after {quiet:?}");
}

#[test]
fn verified_client_is_closed_after_idle() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(front_with(up.addr, ServeOptions { idle: IDLE, ..Default::default() }));
    let mut s = c.handshake();
    // a sealed request renews the timer as any received bytes do
    // timed from before the request: the front counts from the bytes it read, not from when the reply got here
    let t0 = Instant::now();
    assert_eq!(c.call(&mut s, 10, "test_connection")["result"], "echo:test_connection");
    c.expect_closed();
    let quiet = t0.elapsed();
    assert!(quiet >= Duration::from_millis(250), "closed after only {quiet:?} of silence");
    assert!(quiet < Duration::from_secs(2), "closed only after {quiet:?}");
}

#[test]
fn verified_client_sending_heartbeats_stays_open() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(front_with(up.addr, ServeOptions { idle: IDLE_KEPT, ..Default::default() }));
    let mut s = c.handshake();
    for id in 10..25 {
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(c.call(&mut s, id, "test_connection")["result"], "echo:test_connection");
    }
}

#[test]
fn any_received_bytes_renew_the_idle_timer() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(front_with(up.addr, ServeOptions { idle: IDLE_KEPT, ..Default::default() }));
    // one line trickled a byte at a time over more than twice the idle time: never a complete line, never silent
    let line = br#"{"id":5,"method":"test_connection"}"#;
    for b in &line[..20] {
        c.w.write_all(std::slice::from_ref(b)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    c.w.write_all(&line[20..]).unwrap();
    c.w.write_all(b"\r\n").unwrap();
    let r: Value = serde_json::from_str(&c.recv()).unwrap();
    assert_eq!(r["result"], "echo:test_connection");
    c.ping();
}

#[test]
fn upstream_close_closes_the_client() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(front(up.addr));
    let mut s = c.handshake();
    c.call(&mut s, 10, "get_device_state");
    up.conn(0).shutdown(std::net::Shutdown::Both).unwrap();
    c.expect_closed();
}

#[test]
fn client_close_closes_the_upstream() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(front(up.addr));
    let mut s = c.handshake();
    c.call(&mut s, 10, "get_device_state");
    drop(c);
    up.closed.recv_timeout(WAIT).expect("the upstream connection stayed open");
}

#[test]
fn upstream_unreachable_closes_the_client() {
    let gone = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap();
    let mut c = Client::connect(front(gone));
    c.expect_closed();
}

#[test]
fn line_at_the_limit_is_accepted() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(front(up.addr));
    c.ping();
    // a JSON string, not a request, so an unverified session drops it; the connection must survive
    c.send(&format!("\"{}\"", "A".repeat(MAX_LINE - 2)));
    c.ping();
}

#[test]
fn long_line_over_limit_closes() {
    assert_eq!(MAX_LINE, 5 + 4 * 2_097_204_usize.div_ceil(3));
    let up = FakeUpstream::start();
    let mut c = Client::connect(front(up.addr));
    c.ping();
    // the writer may see the reset part-way through: the front stops reading at the limit
    let _ = c.w.write_all("A".repeat(MAX_LINE + 3).as_bytes());
    c.expect_closed();
}

#[test]
fn slow_upstream_does_not_block_other_clients() {
    let up = FakeUpstream::start();
    let addr = front(up.addr);
    let mut a = Client::connect(addr);
    let mut b = Client::connect(addr);
    let mut sa = a.handshake();
    let mut sb = b.handshake();
    let slow = std::thread::spawn(move || a.call(&mut sa, 10, "slow"));
    std::thread::sleep(Duration::from_millis(100));
    let t0 = Instant::now();
    assert_eq!(b.call(&mut sb, 11, "get_device_state")["result"], "echo:get_device_state");
    assert!(t0.elapsed() < Duration::from_secs(1), "the other client waited {:?}", t0.elapsed());
    assert_eq!(slow.join().unwrap()["result"], "echo:slow");
}

fn set_lang(id: u64, lang: &str) -> Value {
    json!({"id": id, "method": "set_setting", "params": {"lang": lang}})
}

#[test]
fn answer_method_is_served_by_system_and_sealed() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    // before the handshake, test_connection is answered by freestar-system and comes back plain (R39)
    c.send(r#"{"id":3,"method":"test_connection"}"#);
    let r: Value = serde_json::from_str(&c.recv()).unwrap();
    assert_eq!((r["id"].clone(), r["result"].clone()), (json!(3), json!("system:test_connection")));
    let mut s = c.handshake();
    let r = c.call(&mut s, 10, "pi_get_time");
    assert_eq!((r["id"].clone(), r["result"].clone()), (json!(10), json!("system:pi_get_time")));
    // a stock method still reaches the stock imager
    assert_eq!(c.call(&mut s, 11, "get_device_state")["result"], "echo:get_device_state");
    assert_eq!(received(&up.log, "pi_get_time"), ["system:pi_get_time"]);
    assert_eq!(received(&up.log, "get_device_state"), ["stock:get_device_state"]);
}

#[test]
fn write_through_goes_to_stock_first_then_system() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    let r = c.call_with(&mut s, set_lang(10, "en"));
    assert_eq!((r["id"].clone(), r["code"].clone(), r["result"].clone()), (json!(10), json!(0), json!("system:set_setting")));
    assert_eq!(received(&up.log, "set_setting"), ["stock:set_setting", "system:set_setting"]);
    // a member Freestar does not own sends the whole request to stock only
    let r = c.call_with(&mut s, json!({"id": 11, "method": "set_setting", "params": {"lang": "en", "stack_dither": {"enable": false}}}));
    assert_eq!(r["result"], "echo:set_setting");
    assert_eq!(received(&up.log, "set_setting"), ["stock:set_setting", "system:set_setting", "stock:set_setting"]);
}

#[test]
fn write_through_rejected_by_stock_returns_stock_error_and_skips_system() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    let r = c.call_with(&mut s, set_lang(10, "reject"));
    assert_eq!((r["id"].clone(), r["code"].clone(), r["error"].clone()), (json!(10), json!(209), json!("invalid value")));
    // the connection is still good, and freestar-system never saw the write
    assert_eq!(c.call(&mut s, 11, "pi_get_time")["result"], "system:pi_get_time");
    assert_eq!(received(&up.log, "set_setting"), ["stock:set_setting"]);
}

#[test]
fn write_through_stock_timeout_returns_500_timeout() {
    let up = FakeUpstream::start();
    let opts = ServeOptions { write_through: Duration::from_millis(300), ..Default::default() };
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), opts));
    let mut s = c.handshake();
    let t0 = Instant::now();
    let r = c.call_with(&mut s, set_lang(10, "late"));
    assert!(t0.elapsed() < Duration::from_millis(750), "the timeout took {:?}", t0.elapsed());
    let mut members: Vec<&str> = r.as_object().unwrap().keys().map(String::as_str).collect();
    members.retain(|m| *m != "Timestamp");
    assert_eq!(members, ["jsonrpc", "method", "error", "code", "id"]);
    assert_eq!((r["method"].clone(), r["error"].clone(), r["code"].clone(), r["id"].clone()), (json!("set_setting"), json!("timeout"), json!(500), json!(10)));
    // stock's late reply (at 800 ms) is dropped: the next line the client gets answers its next request
    std::thread::sleep(Duration::from_millis(700));
    let r = c.call(&mut s, 11, "get_device_state");
    assert_eq!((r["id"].clone(), r["result"].clone()), (json!(11), json!("echo:get_device_state")));
    assert_eq!(received(&up.log, "set_setting"), ["stock:set_setting"]);
}

#[test]
fn system_down_routes_to_stock() {
    let up = FakeUpstream::start();
    let gone = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap();
    let mut c = Client::connect(routed_front(up.addr, gone, ServeOptions::default()));
    let mut s = c.handshake();
    assert_eq!(c.call(&mut s, 10, "pi_get_time")["result"], "echo:pi_get_time");
    assert_eq!(c.call_with(&mut s, set_lang(11, "en"))["result"], "echo:set_setting");
    // a refuse method is never sent to stock: the front answers with its refusal
    let r = c.call_with(&mut s, json!({"id": 12, "method": "popen", "params": {"cmd": "id"}}));
    assert_eq!((r["method"].clone(), r["code"].clone(), r["error"].clone(), r["id"].clone()), (json!("popen"), json!(210), json!("not supported"), json!(12)));
    let r = c.call(&mut s, 13, "format_emmc");
    assert_eq!((r["code"].clone(), r["id"].clone()), (json!(210), json!(13)));
    // the connection is still good, and stock never saw either
    assert_eq!(c.call(&mut s, 14, "get_device_state")["result"], "echo:get_device_state");
    assert!(received(&up.log, "popen").is_empty());
    assert!(received(&up.log, "format_emmc").is_empty());
}

#[test]
fn mixed_batch_with_a_refuse_element_is_answered_by_the_front_whole() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    let batch = json!([{"id": 1, "method": "get_device_state"}, {"id": 2, "method": "popen", "params": {"cmd": "id"}}]);
    let r = c.call_with(&mut s, batch);
    let a = r.as_array().expect("an array reply");
    assert_eq!(a.len(), 2, "{r}");
    assert_eq!((a[0]["id"].clone(), a[0]["code"].clone(), a[0]["error"].clone()), (json!(1), json!(103), json!("method not found")));
    assert_eq!((a[1]["id"].clone(), a[1]["code"].clone(), a[1]["error"].clone()), (json!(2), json!(210), json!("not supported")));
    // the connection is still good; neither stock nor freestar-system saw the batch
    assert_eq!(c.call(&mut s, 3, "pi_get_time")["result"], "system:pi_get_time");
    let log = up.log.lock().unwrap().clone();
    assert_eq!(log, ["system:pi_get_time"]);
}

#[test]
fn held_request_after_a_rejected_write_through_is_answered_second() {
    for _ in 0..5 {
        let up = FakeUpstream::start();
        let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
        let mut s = c.handshake();
        // stock rejects the write-through; the System-bound request with the same id is held until the client has
        // stock's error, so the two replies come in the order the requests were sent
        c.send(&s.seal(&set_lang(7, "reject").to_string()).unwrap());
        c.send(&s.seal(&json!({"id": 7, "method": "pi_get_time"}).to_string()).unwrap());
        let first = c.recv_sealed(&mut s);
        let second = c.recv_sealed(&mut s);
        assert_eq!((first["method"].clone(), first["code"].clone()), (json!("set_setting"), json!(209)), "{first} {second}");
        assert_eq!(second["result"], "system:pi_get_time", "{first} {second}");
    }
}

#[test]
fn system_dies_mid_request_answers_from_stock() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    assert_eq!(c.call(&mut s, 10, "pi_get_time")["result"], "system:pi_get_time");
    // the fake drops its connection on need_reboot without answering: the front resends it to stock
    let r = c.call(&mut s, 11, "need_reboot");
    assert_eq!((r["id"].clone(), r["result"].clone()), (json!(11), json!("echo:need_reboot")));
    // and routes this client to stock from then on
    assert_eq!(c.call(&mut s, 12, "pi_get_time")["result"], "echo:pi_get_time");
    assert_eq!(received(&up.log, "need_reboot"), ["system:need_reboot", "stock:need_reboot"]);
}

#[test]
fn reused_id_during_write_through_is_not_swapped() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    // stock answers the first write-through after 500 ms. Sent on at once, the second write-through with the same id
    // would be answered first and taken for the first's (the client would get stock's late reply as well), and the
    // get_device_state would not wait.
    let t0 = Instant::now();
    c.send(&s.seal(&set_lang(7, "slow").to_string()).unwrap());
    c.send(&s.seal(&json!({"id": 7, "method": "get_device_state"}).to_string()).unwrap());
    c.send(&s.seal(&set_lang(7, "en").to_string()).unwrap());
    let mut replies = Vec::new();
    for _ in 0..3 {
        let r = c.recv_sealed(&mut s);
        replies.push((r["method"].as_str().unwrap().to_owned(), r["result"].as_str().unwrap().to_owned(), t0.elapsed()));
    }
    // the held get_device_state goes to stock as the first write-through's follow-up goes to freestar-system, so the
    // order of replies from the two may vary
    let state: Vec<_> = replies.iter().filter(|r| r.0 == "get_device_state").collect();
    assert_eq!(state.len(), 1, "{replies:?}");
    assert_eq!(state[0].1, "echo:get_device_state");
    assert!(state[0].2 >= Duration::from_millis(450), "get_device_state was not held: answered after {:?}", state[0].2);
    let settings: Vec<_> = replies.iter().filter(|r| r.0 == "set_setting").map(|r| r.1.as_str()).collect();
    assert_eq!(settings, ["system:set_setting", "system:set_setting"], "{replies:?}");
    let stock: Vec<String> = up.log.lock().unwrap().iter().filter(|e| e.starts_with("stock:")).cloned().collect();
    assert_eq!(stock, ["stock:set_setting", "stock:get_device_state", "stock:set_setting"]);
}

#[test]
fn held_request_waits_for_the_system_reply_of_a_write_through() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    // stock accepts the write-through at once, but freestar-system answers it only after 500 ms; the stock-bound request
    // with the same id stays held until then, so the client gets the two replies in the order it sent the requests
    c.send(&s.seal(&set_lang(7, "sysslow").to_string()).unwrap());
    c.send(&s.seal(&json!({"id": 7, "method": "set_setting", "params": {"auto_power_off": true}}).to_string()).unwrap());
    let first = c.recv_sealed(&mut s);
    let second = c.recv_sealed(&mut s);
    assert_eq!(first["result"], "system:set_setting", "{first} {second}");
    assert_eq!(second["result"], "echo:set_setting", "{first} {second}");
}

#[test]
fn stock_reply_to_an_earlier_request_is_not_taken_for_a_write_through() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    // a stock-bound set_setting answered (code 0) after 500 ms, then one that would be a write-through, rejected by
    // stock after 800 ms. The first reply must not be taken for the second's: freestar-system gets nothing.
    c.send(&s.seal(&json!({"id": 7, "method": "set_setting", "params": {"auto_power_off": "slow"}}).to_string()).unwrap());
    c.send(&s.seal(&set_lang(7, "reject_late").to_string()).unwrap());
    let first = c.recv_sealed(&mut s);
    let second = c.recv_sealed(&mut s);
    assert_eq!((first["code"].clone(), first["result"].clone()), (json!(0), json!("echo:set_setting")), "{first} {second}");
    assert_eq!(second["code"], 209, "{first} {second}");
    assert_eq!(received(&up.log, "set_setting"), ["stock:set_setting", "stock:set_setting"]);
}

#[test]
fn write_through_unanswered_by_system_falls_back_to_stock_in_time() {
    let up = FakeUpstream::start();
    let opts = ServeOptions { write_through: Duration::from_secs(1), ..Default::default() };
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), opts));
    let mut s = c.handshake();
    // stock accepts the write-through; freestar-system reads the follow-up but never answers. Within the write-through
    // timeout the front treats it as lost: the follow-up goes to stock again, whose reply the client gets, and the held
    // request with the same id follows it
    let t0 = Instant::now();
    c.send(&s.seal(&set_lang(7, "sysnever").to_string()).unwrap());
    c.send(&s.seal(&json!({"id": 7, "method": "set_setting", "params": {"auto_power_off": true}}).to_string()).unwrap());
    let first = c.recv_sealed(&mut s);
    let second = c.recv_sealed(&mut s);
    let took = t0.elapsed();
    assert!(took < Duration::from_millis(2500), "replies took {took:?}");
    assert_eq!((first["id"].clone(), first["code"].clone(), first["result"].clone()), (json!(7), json!(0), json!("echo:set_setting")));
    assert_eq!((second["id"].clone(), second["result"].clone()), (json!(7), json!("echo:set_setting")));
    assert_eq!(received(&up.log, "set_setting"), ["stock:set_setting", "system:set_setting", "stock:set_setting", "stock:set_setting"]);
    // the client is on stock until one more such timeout has passed, when freestar-system is tried again; the window is the timeout, so
    // it has to be well over what two replies take (300 ms of it lost the race in full runs, D115)
    assert_eq!(c.call(&mut s, 8, "pi_get_time")["result"], "echo:pi_get_time");
}

#[test]
fn system_reply_to_an_id_never_sent_is_not_delivered() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    let r = c.call_with(&mut s, set_lang(7, "sysextra"));
    assert_eq!((r["id"].clone(), r["result"].clone()), (json!(7), json!("system:set_setting")));
    // the stray id-999 reply was dropped: the next line answers the next request
    let r = c.call(&mut s, 8, "get_device_state");
    assert_eq!((r["id"].clone(), r["result"].clone()), (json!(8), json!("echo:get_device_state")));
}

#[test]
fn slow_system_reply_after_the_fallback_is_not_delivered() {
    let up = FakeUpstream::start();
    let opts = ServeOptions { write_through: Duration::from_millis(200), ..Default::default() };
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), opts));
    let mut s = c.handshake();
    // freestar-system answers after 500 ms, past the 200 ms deadline: the client gets stock's reply to the resend only
    let r = c.call_with(&mut s, set_lang(7, "sysslow"));
    assert_eq!((r["id"].clone(), r["result"].clone()), (json!(7), json!("echo:set_setting")));
    std::thread::sleep(Duration::from_millis(500));
    let r = c.call(&mut s, 8, "get_device_state");
    assert_eq!((r["id"].clone(), r["result"].clone()), (json!(8), json!("echo:get_device_state")));
}

#[test]
fn two_system_requests_with_one_id_both_get_replies() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    c.send(&s.seal(&json!({"id": 10, "method": "pi_get_time"}).to_string()).unwrap());
    c.send(&s.seal(&json!({"id": 10, "method": "pi_get_time"}).to_string()).unwrap());
    for _ in 0..2 {
        let r = c.recv_sealed(&mut s);
        assert_eq!((r["id"].clone(), r["result"].clone()), (json!(10), json!("system:pi_get_time")));
    }
}

#[test]
fn refuse_request_goes_to_system_while_it_is_up() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    let r = c.call_with(&mut s, json!({"id": 5, "method": "popen", "params": {"cmd": "id"}}));
    assert_eq!((r["id"].clone(), r["result"].clone()), (json!(5), json!("system:popen")));
    assert_eq!(received(&up.log, "popen"), ["system:popen"]);
}

#[test]
fn inflight_refuse_request_is_answered_by_the_front_when_system_is_lost() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    // freestar-system holds popen unanswered, then drops the connection on need_reboot: both are inflight when it is
    // lost. need_reboot is resent to stock; popen is answered by the front and never reaches stock
    c.send(&s.seal(&json!({"id": 5, "method": "popen", "params": {"lang": "sysnever"}}).to_string()).unwrap());
    c.send(&s.seal(&json!({"id": 6, "method": "need_reboot"}).to_string()).unwrap());
    let mut by_id = std::collections::HashMap::new();
    for _ in 0..2 {
        let r = c.recv_sealed(&mut s);
        by_id.insert(r["id"].as_u64().unwrap(), r);
    }
    let refused = &by_id[&5];
    assert_eq!((refused["method"].clone(), refused["code"].clone(), refused["error"].clone()), (json!("popen"), json!(210), json!("not supported")));
    assert_eq!(by_id[&6]["result"], "echo:need_reboot");
    assert_eq!(received(&up.log, "popen"), ["system:popen"]);
    assert_eq!(received(&up.log, "need_reboot"), ["system:need_reboot", "stock:need_reboot"]);
}

/// `method` with params nested `depth` arrays deep.
fn nested(method: &str, depth: usize) -> String {
    format!(r#"{{"id":1,"method":"{method}","params":{}1{}}}"#, "[".repeat(depth), "]".repeat(depth))
}

/// The log entries of requests that reached the fake imager.
fn stock_received(log: &Log) -> Vec<String> {
    log.lock().unwrap().iter().filter(|e| e.starts_with("stock:")).cloned().collect()
}

#[test]
fn sealed_refuse_request_too_deep_to_parse_closes_and_never_reaches_stock() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    // past serde_json's recursion limit (128), which the stock imager's parser still accepts
    let req = nested("popen", 129);
    assert!(serde_json::from_str::<Value>(&req).is_err(), "the request must be past serde_json's depth limit");
    c.send(&s.seal(&req).unwrap());
    c.expect_closed();
    assert_eq!(stock_received(&up.log), Vec::<String>::new());
}

#[test]
fn sealed_truncated_request_closes_and_never_reaches_stock() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    c.send(&s.seal(r#"{"id":1,"method":"popen","params":{"cmd":"id"}"#).unwrap());
    c.expect_closed();
    assert_eq!(stock_received(&up.log), Vec::<String>::new());
}

#[test]
fn unverified_request_too_deep_to_parse_closes_and_never_reaches_stock() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(front(up.addr));
    c.ping();
    c.send(&nested("test_connection", 129));
    c.expect_closed();
    assert_eq!(stock_received(&up.log), Vec::<String>::new());
}

#[test]
fn sealed_request_nested_ten_deep_reaches_stock() {
    let up = FakeUpstream::start();
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), ServeOptions::default()));
    let mut s = c.handshake();
    let req: Value = serde_json::from_str(&nested("get_device_state", 10)).unwrap();
    let r = c.call_with(&mut s, req);
    assert_eq!((r["id"].clone(), r["result"].clone()), (json!(1), json!("echo:get_device_state")));
    assert_eq!(received(&up.log, "get_device_state"), ["stock:get_device_state"]);
}

// ---- the camera hand-over: Stack and View daemons behind the front ----

/// A stand-in for the stack or view daemon on a Unix socket: one request per connection, as the real control sockets are. It answers
/// `{"jsonrpc","method","id","code":0,"result":"<name>:<method>"}` (the id is whatever the front sent), logs `<name>:<method>`,
/// sleeps 2 s first when `params.slow` is true, and attaches one `AutoFocus` event to the reply of `start_auto_focuse`.
fn fake_camera(name: &'static str, log: Log) -> std::path::PathBuf {
    fake_camera_at(name, log, camera_socket(name), Default::default(), Default::default())
}

fn camera_socket(name: &str) -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("front-{name}-{}-{n}.sock", std::process::id()))
}

/// The events a fake daemon returns, once, from its next `poll_events`; and how many times it was polled.
type Queue = Arc<Mutex<Vec<Value>>>;
type Polls = Arc<std::sync::atomic::AtomicUsize>;

fn fake_camera_at(name: &'static str, log: Log, path: std::path::PathBuf, queue: Queue, polls: Polls) -> std::path::PathBuf {
    let _ = std::fs::remove_file(&path);
    let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(s) = s else { break };
            let (log, queue, polls) = (log.clone(), queue.clone(), polls.clone());
            std::thread::spawn(move || {
                let mut line = String::new();
                if BufReader::new(s.try_clone().unwrap()).read_line(&mut line).is_err() {
                    return;
                }
                let v: Value = serde_json::from_str(line.trim()).unwrap();
                let method = v["method"].as_str().unwrap_or_default().to_owned();
                let mut w = s;
                if method == "poll_events" {
                    polls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let events = std::mem::take(&mut *queue.lock().unwrap());
                    let _ = writeln!(w, "{}", json!({"jsonrpc": "2.0", "method": method, "id": v["id"], "code": 0, "result": events, "events": []}));
                    return;
                }
                log.lock().unwrap().push(format!("{name}:{method}"));
                if v["params"]["slow"] == true {
                    std::thread::sleep(Duration::from_secs(2));
                }
                let mut reply = json!({"jsonrpc": "2.0", "method": method, "id": v["id"], "code": 0, "result": format!("{name}:{method}")});
                if method == "get_stack_state" || method == "get_view_state" {
                    reply["result"] = if method == "get_view_state" { if name == "scenery" { json!({"View": {"state": "working", "mode": "scenery"}}) } else if name == "live" { json!({"View": {"state": "working", "mode": "star"}}) } else { json!({"View": {"from": name}}) } } else { json!({"from": name}) };
                }
                if v["params"]["reject"] == true {
                    reply["code"] = json!(207);
                }
                if method == "start_auto_focuse" {
                    reply["events"] = json!([{"Event": "AutoFocus", "state": "working"}]);
                }
                if method == "iscope_stop_view" {
                    reply["events"] = json!([{"Event": "View", "state": "cancel"}]);
                }
                let _ = writeln!(w, "{reply}");
            });
        }
    });
    path
}

/// The front with the camera hand-over on (its flag file exists) or off, the daemons at the given sockets.
fn camera_front(upstream: SocketAddr, system: SocketAddr, stack: &std::path::Path, view: &std::path::Path, on: bool) -> SocketAddr {
    camera_front_flag(upstream, system, stack, view, on, Duration::from_secs(8)).0
}

/// As `camera_front`, also giving the flag file, so a test can remove or create it.
fn camera_front_flag(upstream: SocketAddr, system: SocketAddr, stack: &std::path::Path, view: &std::path::Path, on: bool, camera_timeout: Duration) -> (SocketAddr, std::path::PathBuf) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let flag = std::env::temp_dir().join(format!("front-flag-{}-{n}", std::process::id()));
    let _ = std::fs::remove_file(&flag);
    if on {
        std::fs::write(&flag, "").unwrap();
    }
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = l.local_addr().unwrap();
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let cfg = Config {
        listen_port: addr.port(),
        upstream,
        system,
        classification: here.join("../system/classification.json"),
        stack_routes: here.join("stack-routes.json"),
        stack: stack.to_path_buf(),
        view: view.to_path_buf(),
        optics: view.with_extension("optics"),
        handover_flag: flag.clone(),
        ..Default::default()
    };
    let key = Arc::new(seestar_crypto::parse_public_key(TEST_PUBLIC).unwrap());
    let opts = ServeOptions { event_poll: Duration::from_millis(40), camera_timeout, ..Default::default() };
    std::thread::spawn(move || serve_with(l, cfg, key, opts));
    (addr, flag)
}

#[test]
fn a_camera_request_is_answered_by_the_daemon_with_the_clients_id() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    for id in [json!(1), json!("abc"), json!(18446744073709551615u64), json!(4294967299u64)] {
        let r = c.call_with(&mut s, json!({"id": id, "method": "iscope_start_stack", "params": {"restart": true}}));
        assert_eq!((r["id"].clone(), r["result"].clone(), r["code"].clone()), (id, json!("stack:iscope_start_stack"), json!(0)));
        assert!(r["Timestamp"].is_string(), "{r}");
    }
    let r = c.call(&mut s, 5, "iscope_start_view");
    assert_eq!(r["result"], "view:iscope_start_view");
    // nothing reached the stock imager
    assert_eq!(received(&up.log, "iscope_start_stack"), ["stack:iscope_start_stack"; 4]);
    assert!(received(&up.log, "iscope_start_view").iter().all(|e| e.starts_with("view:")));
}

#[test]
fn with_the_hand_over_off_a_camera_request_goes_to_stock_as_before() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, false));
    let mut s = c.handshake();
    assert_eq!(c.call(&mut s, 1, "iscope_start_stack")["result"], "echo:iscope_start_stack");
    assert_eq!(received(&up.log, "iscope_start_stack"), ["stock:iscope_start_stack"]);
}

#[test]
fn a_daemon_that_is_down_gives_an_error_and_the_next_request_still_works() {
    let up = FakeUpstream::start();
    let gone = std::env::temp_dir().join("front-no-such-daemon.sock");
    let _ = std::fs::remove_file(&gone);
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &gone, &gone, true));
    let mut s = c.handshake();
    let r = c.call(&mut s, 1, "iscope_start_stack");
    assert_eq!((r["id"].clone(), r["code"].clone(), r["error"].clone()), (json!(1), json!(207), json!("camera service unavailable")));
    assert_eq!(c.call(&mut s, 2, "get_device_state")["result"], "echo:get_device_state");
}

#[test]
fn a_slow_daemon_does_not_block_another_request_on_the_same_client() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    c.send(&s.seal(&json!({"id": 1, "method": "iscope_start_stack", "params": {"slow": true}}).to_string()).unwrap());
    let t0 = Instant::now();
    let r = c.call(&mut s, 2, "get_device_state");
    assert_eq!(r["result"], "echo:get_device_state");
    assert!(t0.elapsed() < Duration::from_millis(1000), "blocked behind the slow daemon: {:?}", t0.elapsed());
    let slow = c.recv_sealed(&mut s);
    assert_eq!((slow["id"].clone(), slow["result"].clone()), (json!(1), json!("stack:iscope_start_stack")));
}

#[test]
fn a_batch_of_camera_requests_is_answered_in_order_and_a_mixed_batch_goes_to_stock() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    c.send(&s.seal(r#"[{"id":1,"method":"iscope_start_stack"},{"id":2,"method":"get_stack_state"},{"id":3,"method":"iscope_start_view"}]"#).unwrap());
    let r = c.recv_sealed(&mut s);
    let ids: Vec<Value> = r.as_array().unwrap().iter().map(|e| e["id"].clone()).collect();
    let results: Vec<Value> = r.as_array().unwrap().iter().map(|e| e["result"].clone()).collect();
    assert_eq!(ids, [json!(1), json!(2), json!(3)]);
    assert_eq!(results, [json!("stack:iscope_start_stack"), json!({"from": "stack"}), json!("view:iscope_start_view")]);
    // a batch mixing a camera method with another goes whole to stock, as any mixed batch does
    c.send(&s.seal(r#"[{"id":4,"method":"iscope_start_stack"},{"id":5,"method":"get_device_state"}]"#).unwrap());
    // (the fake stock answers any line as one request, so only that a reply came back, and from where the request went, is checked)
    let _ = c.recv_sealed(&mut s);
    assert_eq!(received(&up.log, "iscope_start_stack"), ["stack:iscope_start_stack"], "the camera daemon saw only the first batch's request");
}

#[test]
fn events_attached_to_a_daemon_reply_follow_it() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    let r = c.call(&mut s, 1, "start_auto_focuse");
    assert_eq!(r["result"], "stack:start_auto_focuse");
    let ev = c.recv_sealed(&mut s);
    assert_eq!((ev["Event"].clone(), ev["state"].clone()), (json!("AutoFocus"), json!("working")));
    assert!(ev["Timestamp"].is_string() && ev.get("id").is_none(), "{ev}");
}

fn event(name: &str, n: u64) -> Value {
    json!({"Event": name, "state": "working", "n": n})
}

fn wait_polls(polls: &Polls, more: usize) {
    let start = polls.load(std::sync::atomic::Ordering::SeqCst);
    let t0 = Instant::now();
    while polls.load(std::sync::atomic::Ordering::SeqCst) < start + more {
        assert!(t0.elapsed() < WAIT, "the front is not polling");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn an_event_reaches_every_connected_client_once() {
    let up = FakeUpstream::start();
    let (queue, polls) = (Queue::default(), Polls::default());
    let stack = fake_camera_at("stack", up.log.clone(), camera_socket("stack"), queue.clone(), polls.clone());
    let view = fake_camera("view", up.log.clone());
    let addr = camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true);
    let (mut a, mut b) = (Client::connect(addr), Client::connect(addr));
    let (mut sa, mut sb) = (a.handshake(), b.handshake());
    queue.lock().unwrap().push(event("Stack", 1));
    for (c, s) in [(&mut a, &mut sa), (&mut b, &mut sb)] {
        let e = c.recv_sealed(s);
        assert_eq!((e["Event"].clone(), e["n"].clone()), (json!("Stack"), json!(1)));
        assert!(e["Timestamp"].is_string() && e.get("id").is_none(), "{e}");
    }
    // not again, and not duplicated
    wait_polls(&polls, 3);
    assert!(a.try_recv_sealed(&mut sa, Duration::from_millis(150)).is_none());
    assert!(b.try_recv_sealed(&mut sb, Duration::from_millis(150)).is_none());
}

#[test]
fn a_client_that_connects_later_gets_no_old_events() {
    let up = FakeUpstream::start();
    let (queue, polls) = (Queue::default(), Polls::default());
    let stack = fake_camera_at("stack", up.log.clone(), camera_socket("stack"), queue.clone(), polls.clone());
    let view = fake_camera("view", up.log.clone());
    let addr = camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true);
    // an event while nobody is connected is drained and dropped
    queue.lock().unwrap().push(event("Stack", 1));
    wait_polls(&polls, 4);
    let mut c = Client::connect(addr);
    let mut s = c.handshake();
    assert!(c.try_recv_sealed(&mut s, Duration::from_millis(300)).is_none());
    queue.lock().unwrap().push(event("Stack", 2));
    assert_eq!(c.recv_sealed(&mut s)["n"], 2);
}

#[test]
fn a_client_that_leaves_stops_receiving_and_the_pump_goes_on() {
    let up = FakeUpstream::start();
    let (queue, polls) = (Queue::default(), Polls::default());
    let stack = fake_camera_at("stack", up.log.clone(), camera_socket("stack"), queue.clone(), polls.clone());
    let view = fake_camera("view", up.log.clone());
    let addr = camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true);
    let mut a = Client::connect(addr);
    let mut b = Client::connect(addr);
    let (_sa, mut sb) = (a.handshake(), b.handshake());
    drop(a);
    std::thread::sleep(Duration::from_millis(150));
    queue.lock().unwrap().push(event("Stack", 7));
    assert_eq!(b.recv_sealed(&mut sb)["n"], 7);
    queue.lock().unwrap().push(event("Stack", 8));
    assert_eq!(b.recv_sealed(&mut sb)["n"], 8);
}

#[test]
fn with_the_flag_removed_the_pump_does_not_poll() {
    let up = FakeUpstream::start();
    let (queue, polls) = (Queue::default(), Polls::default());
    let stack = fake_camera_at("stack", up.log.clone(), camera_socket("stack"), queue.clone(), polls.clone());
    let view = fake_camera("view", up.log.clone());
    let (addr, flag) = camera_front_flag(up.addr, fake_system(up.log.clone()), &stack, &view, true, Duration::from_secs(8));
    let mut c = Client::connect(addr);
    let mut s = c.handshake();
    wait_polls(&polls, 2);
    std::fs::remove_file(&flag).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    let before = polls.load(std::sync::atomic::Ordering::SeqCst);
    queue.lock().unwrap().push(event("Stack", 1));
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(polls.load(std::sync::atomic::Ordering::SeqCst), before, "polled with the hand-over off");
    assert!(c.try_recv_sealed(&mut s, Duration::from_millis(100)).is_none());
    // and it starts again when the flag comes back
    std::fs::write(&flag, "").unwrap();
    assert_eq!(c.recv_sealed(&mut s)["n"], 1);
}

#[test]
fn a_daemon_that_restarts_is_picked_up_again() {
    let up = FakeUpstream::start();
    let (queue, polls) = (Queue::default(), Polls::default());
    let stack = camera_socket("stack");
    let view = fake_camera("view", up.log.clone());
    let addr = camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true);
    let mut c = Client::connect(addr);
    let mut s = c.handshake();
    // the stack daemon is not there yet: nothing, and no trouble
    assert!(c.try_recv_sealed(&mut s, Duration::from_millis(200)).is_none());
    fake_camera_at("stack", up.log.clone(), stack, queue.clone(), polls.clone());
    queue.lock().unwrap().push(event("Stack", 3));
    assert_eq!(c.recv_sealed(&mut s)["n"], 3);
}

#[test]
fn with_the_hand_over_on_get_view_state_has_the_daemons_stack_and_view() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    let r = c.call(&mut s, 4, "get_view_state");
    assert_eq!(r["id"], 4);
    assert_eq!((r["result"]["Stack"].clone(), r["result"]["View"].clone()), (json!({"state": "stock"}), json!({"from": "view"})));
    assert_eq!(r["result"]["Compass"], json!({"x": 1}), "the rest is stock's");
    // stock was asked, and so was the view daemon (the stack daemon answers get_stack_state, not this)
    let seen = received(&up.log, "get_view_state");
    assert!(seen.contains(&"stock:get_view_state".to_owned()) && seen.contains(&"view:get_view_state".to_owned()), "{seen:?}");
}

#[test]
fn with_a_daemon_down_get_view_state_is_stocks_member() {
    let up = FakeUpstream::start();
    let gone = std::env::temp_dir().join("front-no-such-daemon-2.sock");
    let _ = std::fs::remove_file(&gone);
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &gone, &gone, true));
    let mut s = c.handshake();
    let r = c.call(&mut s, 4, "get_view_state");
    assert_eq!((r["result"]["Stack"].clone(), r["result"]["View"].clone()), (json!({"state": "stock"}), json!({"state": "stock"})));
}

#[test]
fn without_the_hand_over_get_view_state_is_stocks_alone() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, false));
    let mut s = c.handshake();
    let r = c.call(&mut s, 4, "get_view_state");
    assert_eq!((r["result"]["Stack"].clone(), r["result"]["View"].clone()), (json!({"state": "stock"}), json!({"state": "stock"})));
    assert_eq!(received(&up.log, "get_view_state"), ["stock:get_view_state"]);
}

#[test]
fn the_app_session_end_to_end() {
    // the steps tools/validation/app_session.py takes: status, view, stack with its events, the merged state, then stop
    let up = FakeUpstream::start();
    let (queue, polls) = (Queue::default(), Polls::default());
    let stack = fake_camera_at("stack", up.log.clone(), camera_socket("stack"), queue.clone(), polls.clone());
    let view = fake_camera("view", up.log.clone());
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    assert_eq!(c.call(&mut s, 1, "test_connection")["code"], 0);
    assert_eq!(c.call(&mut s, 2, "iscope_start_view")["result"], "view:iscope_start_view");
    assert_eq!(c.call(&mut s, 3, "iscope_start_stack")["result"], "stack:iscope_start_stack");
    queue.lock().unwrap().push(json!({"Event": "Stack", "state": "working"}));
    let ev = c.recv_sealed(&mut s);
    assert_eq!((ev["Event"].clone(), ev["state"].clone()), (json!("Stack"), json!("working")));
    let st = c.call(&mut s, 4, "get_view_state");
    assert_eq!((st["result"]["Stack"].clone(), st["result"]["View"].clone()), (json!({"state": "stock"}), json!({"from": "view"})));
    assert_eq!(c.call(&mut s, 5, "iscope_stop_stack")["result"], "stack:iscope_stop_stack");
    assert_eq!(c.call(&mut s, 6, "iscope_stop_view")["result"], "view:iscope_stop_view");
    // nothing a camera step sends reached the stock imager
    let stock: Vec<String> = up.log.lock().unwrap().iter().filter(|e| e.starts_with("stock:")).cloned().collect();
    assert!(stock.iter().all(|e| e == "stock:test_connection" || e == "stock:get_view_state"), "{stock:?}");
}

#[test]
fn camera_requests_on_one_client_reach_the_daemon_and_are_answered_in_the_order_sent() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    // the first is slow at the daemon; the second must not overtake it (stop then start must stay stop then start)
    c.send(&s.seal(&json!({"id": 1, "method": "iscope_stop_view", "params": {"slow": true}}).to_string()).unwrap());
    c.send(&s.seal(&json!({"id": 2, "method": "iscope_start_view"}).to_string()).unwrap());
    // (the app's own stop of the view does send its View event; only the replies are looked at)
    let mut ids = Vec::new();
    while ids.len() < 2 {
        let m = c.recv_sealed(&mut s);
        if m.get("Event").is_none() {
            ids.push(m["id"].clone());
        }
    }
    assert_eq!(ids, [json!(1), json!(2)]);
    let seen: Vec<String> = up.log.lock().unwrap().iter().filter(|e| e.starts_with("view:")).cloned().collect();
    assert_eq!(seen, ["view:iscope_stop_view", "view:iscope_start_view"]);
}

#[test]
fn a_batch_to_a_daemon_that_never_answers_ends_by_one_deadline_and_long_batches_are_cut() {
    let up = FakeUpstream::start();
    // a daemon that accepts and never answers
    let hung = std::env::temp_dir().join(format!("front-hung-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&hung);
    let l = std::os::unix::net::UnixListener::bind(&hung).unwrap();
    std::thread::spawn(move || {
        let mut keep = Vec::new();
        for s in l.incoming() {
            keep.push(s);
        }
    });
    let mut c = Client::connect(camera_front_flag(up.addr, fake_system(up.log.clone()), &hung, &hung, true, Duration::from_millis(400)).0);
    let mut s = c.handshake();
    let batch: Vec<Value> = (0..6).map(|i| json!({"id": i, "method": "get_stack_state"})).collect();
    let t0 = Instant::now();
    c.send(&s.seal(&Value::Array(batch).to_string()).unwrap());
    let r = c.recv_sealed(&mut s);
    assert_eq!(r.as_array().unwrap().len(), 6);
    assert!(r.as_array().unwrap().iter().all(|e| e["code"] == 207), "{r}");
    assert!(t0.elapsed() < Duration::from_millis(1100), "six calls took their timeouts one after another: {:?}", t0.elapsed());
}


#[test]
fn a_request_that_takes_the_camera_stops_the_live_view_first() {
    // Seen on the unit (release 401): the view holds the camera, so a stack start queued behind it and stackd stopped answering.
    for method in ["iscope_start_stack", "start_create_dark", "start_single_expose", "start_exposure", "start_auto_focuse", "start_create_calib_frame"] {
        let up = FakeUpstream::start();
        let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
        let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
        let mut s = c.handshake();
        let r = c.call(&mut s, 7, method);
        assert_eq!((r["id"].clone(), r["result"].clone()), (json!(7), json!(format!("stack:{method}"))), "the client gets the daemon's own reply, not the stop's");
        // (a stack start first asks whether the capture is continuous, which starts nothing)
        let log: Vec<String> = up.log.lock().unwrap().iter().filter(|l| *l != "stack:prepare_stack" && *l != "view:get_view_state").cloned().collect();
        assert_eq!(log, vec!["view:iscope_stop_view".to_string(), format!("stack:{method}")], "{method}: the view is stopped before the daemon is asked");
    }
}

/// An app's autofocus from the view `name`, then `between`, then the sweep's last event; the view starts asked for after it.
fn view_starts_after_a_focus(name: &'static str, between: Option<&str>, end: &str) -> usize {
    let up = FakeUpstream::start();
    let queue: Queue = Default::default();
    let polls: Polls = Default::default();
    let stack = fake_camera_at("stack", up.log.clone(), camera_socket("stack"), queue.clone(), polls);
    let view = fake_camera(name, up.log.clone());
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    c.call(&mut s, 7, "start_auto_focuse");
    if let Some(method) = between {
        c.call(&mut s, 8, method);
    }
    let start = format!("{name}:iscope_start_view");
    let count = || up.log.lock().unwrap().iter().filter(|l| **l == start).count();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(count(), usize::from(between == Some("iscope_start_view")), "only the client's own start while the sweep runs");
    queue.lock().unwrap().push(json!({"Event": "AutoFocus", "state": end}));
    std::thread::sleep(Duration::from_millis(600));
    count()
}

#[test]
fn a_focus_from_a_live_view_brings_the_view_back_when_it_ends() {
    for end in ["complete", "fail", "cancel"] {
        assert_eq!(view_starts_after_a_focus("live", None, end), 1, "{end}");
    }
}

#[test]
fn a_view_stopped_during_a_focus_stays_stopped() {
    assert_eq!(view_starts_after_a_focus("live", Some("iscope_stop_view"), "complete"), 0);
}

#[test]
fn a_view_or_plan_asked_for_during_a_focus_takes_the_place_of_the_old_view() {
    // the view starts counted include the client's own
    assert_eq!(view_starts_after_a_focus("live", Some("iscope_start_view"), "complete"), 1);
    assert_eq!(view_starts_after_a_focus("live", Some("set_view_plan"), "complete"), 0);
}

#[test]
fn a_refused_focus_gives_the_view_back_at_once() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("live", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    let r = c.call_with(&mut s, json!({"id": 7, "method": "start_auto_focuse", "params": {"reject": true}}));
    assert_eq!(r["code"], 207, "{r}");
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(up.log.lock().unwrap().iter().filter(|l| *l == "live:iscope_start_view").count(), 1);
}

#[test]
fn a_focus_with_no_live_view_starts_none() {
    assert_eq!(view_starts_after_a_focus("view", None, "complete"), 0);
}

#[test]
fn the_front_estimates_a_mosaics_time_itself_under_the_hand_over() {
    // stock has no camera then and answers 318 (seen on a unit)
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    // one center: four frames and two more for the goto, at the default 10 s
    let r = c.call_with(&mut s, json!({"id": 7, "method": "set_setting", "params": {"mosaic": {"scale": 1.0, "angle": 0}}}));
    assert_eq!((r["id"].clone(), r["code"].clone(), r["result"]["estimated_hours"].clone()), (json!(7), json!(0), json!(60.0 / 3600.0)), "{r}");
    // 1.5 is two by four centers
    let r = c.call_with(&mut s, json!({"id": 8, "method": "set_setting", "params": {"mosaic": {"scale": 1.5, "angle": 30}}}));
    assert_eq!(r["result"]["estimated_hours"], json!(8.0 * 60.0 / 3600.0), "{r}");
    assert!(received(&up.log, "set_setting").is_empty(), "nothing goes to stock");
}

#[test]
fn a_focus_during_scenery_goes_to_the_view_and_leaves_it_running() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("scenery", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    let r = c.call(&mut s, 7, "start_auto_focuse");
    assert_eq!(r["result"], json!("scenery:start_auto_focuse"), "{r}");
    let log: Vec<String> = up.log.lock().unwrap().iter().filter(|l| *l != "scenery:get_view_state").cloned().collect();
    assert_eq!(log, vec!["scenery:start_auto_focuse".to_string()], "nothing stops the view and stackd is not asked");
}

#[test]
fn photo_video_and_zoom_requests_reach_the_view_daemon_and_other_settings_stay_with_stock() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    for method in ["save_image", "start_record_avi", "stop_record_avi"] {
        assert_eq!(c.call(&mut s, 7, method)["result"], json!(format!("view:{method}")), "{method}");
    }
    let mut set = |params: Value| {
        c.send(&s.seal(&json!({"id": 8, "method": "set_setting", "params": params}).to_string()).unwrap());
        c.recv_sealed(&mut s)["result"].clone()
    };
    assert_eq!(set(json!({"rtsp_roi_index": 2})), json!("view:set_setting"));
    for params in [json!({"ae_bri_percent": 33.25}), json!({"manual_exp": true}), json!({"isp_exp_ms": 1}), json!({"isp_gain": 400})] {
        assert_eq!(set(params.clone()), json!("view:set_setting"), "{params}");
    }
    assert_ne!(set(json!({"exp_ms": {"stack_l": 10000}})), json!("view:set_setting"));
    assert_ne!(set(json!({"rtsp_roi_index": 1, "auto_af": true})), json!("view:set_setting"), "stock keeps a mixed request whole");
    let mut get = |params: Value| {
        c.send(&s.seal(&json!({"id": 9, "method": "get_control_value", "params": params}).to_string()).unwrap());
        c.recv_sealed(&mut s)["result"].clone()
    };
    for params in [json!({"name": "temperature"}), json!(["temperature"])] {
        assert_eq!(get(params.clone()), json!("view:get_control_value"), "{params}");
    }
    assert_ne!(get(json!({"name": "gain"})), json!("view:get_control_value"), "other controls stay with stock");
    let log = up.log.lock().unwrap().clone();
    assert!(!log.iter().any(|l| l == "view:iscope_stop_view"), "none of them stops the picture: {log:?}");
}

#[test]
fn only_camera_users_stop_the_view_and_a_batch_stops_it_once() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    for method in ["get_stack_state", "iscope_stop_stack", "iscope_start_view", "get_view_state"] {
        c.call(&mut s, 1, method);
    }
    let seen = received(&up.log, "iscope_stop_view");
    assert!(seen.is_empty(), "{seen:?}");
    up.log.lock().unwrap().clear();
    c.send(&s.seal(r#"[{"id":1,"method":"iscope_start_stack"},{"id":2,"method":"start_create_dark"}]"#).unwrap());
    let r = c.recv_sealed(&mut s);
    assert_eq!(r.as_array().unwrap().len(), 2);
    let log = up.log.lock().unwrap().clone();
    assert_eq!(log.iter().filter(|e| *e == "view:iscope_stop_view").count(), 1, "{log:?}");
}

#[test]
fn a_view_daemon_that_is_down_does_not_stop_a_stack_start() {
    let up = FakeUpstream::start();
    let stack = fake_camera("stack", up.log.clone());
    let gone = std::env::temp_dir().join("front-no-view-daemon.sock");
    let _ = std::fs::remove_file(&gone);
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &gone, true));
    let mut s = c.handshake();
    let r = c.call(&mut s, 3, "iscope_start_stack");
    assert_eq!((r["id"].clone(), r["result"].clone(), r["code"].clone()), (json!(3), json!("stack:iscope_start_stack"), json!(0)));
}


#[test]
fn the_views_stop_before_a_camera_request_is_not_shown_to_the_app() {
    // Seen on the unit (release 409): the app saw the view cancel, took the capture session as over and left it. On stock the stack
    // starts inside the view, so the app never sees the view end.
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    let r = c.call(&mut s, 9, "iscope_start_stack");
    assert_eq!(r["result"], "stack:iscope_start_stack");
    assert!(received(&up.log, "iscope_stop_view").len() == 1, "the view was stopped");
    // no event follows: a poll of the front's event stream would carry the View cancel if it were kept
    c.send(&s.seal(&json!({"id": 10, "method": "get_stack_state"}).to_string()).unwrap());
    for _ in 0..4 {
        let m = c.recv_sealed(&mut s);
        assert!(m.get("Event").is_none_or(|e| e != "View"), "the app was told the view ended: {m}");
        if m["id"] == 10 {
            break;
        }
    }
}

// ---- the session recorder (debug only) ----

/// A scratch directory and a flag path in it; the flag exists when `on`.
fn rec_dirs(on: bool) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!("front-rec-bb-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let flag = base.join("record-session");
    if on {
        std::fs::write(&flag, "").unwrap();
    }
    (base.join("rec"), flag, base)
}

fn recording_front(upstream: SocketAddr, flag: &std::path::Path, dir: &std::path::Path) -> SocketAddr {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = l.local_addr().unwrap();
    let cfg = Config { listen_port: addr.port(), upstream, record_flag: flag.to_path_buf(), record_dir: dir.to_path_buf(), ..Default::default() };
    let key = Arc::new(seestar_crypto::parse_public_key(TEST_PUBLIC).unwrap());
    std::thread::spawn(move || serve_with(l, cfg, key, ServeOptions::default()));
    addr
}

/// The records of the one recording file in `dir`, once at least `want` lines are there.
fn records(dir: &std::path::Path, want: usize) -> Vec<Value> {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let all: Vec<Value> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(|e| std::fs::read_to_string(e.path()).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect::<Vec<Value>>())
            .collect();
        if all.len() >= want || Instant::now() > end {
            return all;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn has(recs: &[Value], dir: &str, pred: impl Fn(&Value) -> bool) -> bool {
    recs.iter().any(|r| r["d"] == dir && pred(&r["m"]))
}

#[test]
fn with_the_flag_a_session_is_recorded_both_ways() {
    let up = FakeUpstream::start();
    let (dir, flag, _base) = rec_dirs(true);
    let mut c = Client::connect(recording_front(up.addr, &flag, &dir));
    let mut s = c.handshake();
    assert_eq!(c.call(&mut s, 10, "get_device_state")["result"], "echo:get_device_state");
    let recs = records(&dir, 2);
    assert!(has(&recs, "app", |m| m["method"] == "get_device_state"), "{recs:?}");
    assert!(has(&recs, "imager", |m| m["id"] == 10 && m["result"] == "echo:get_device_state"), "{recs:?}");
    assert!(!has(&recs, "app", |m| m["method"] == "verify_client" || m["method"] == "get_verify_str"), "the handshake was recorded");
}

#[test]
fn without_the_flag_nothing_is_recorded_and_no_directory_is_made() {
    let up = FakeUpstream::start();
    let (dir, flag, _base) = rec_dirs(false);
    let mut c = Client::connect(recording_front(up.addr, &flag, &dir));
    let mut s = c.handshake();
    assert_eq!(c.call(&mut s, 10, "get_device_state")["result"], "echo:get_device_state");
    assert!(!dir.exists());
}

#[test]
fn two_clients_record_under_their_own_numbers() {
    let up = FakeUpstream::start();
    let (dir, flag, _base) = rec_dirs(true);
    let addr = recording_front(up.addr, &flag, &dir);
    let (mut a, mut b) = (Client::connect(addr), Client::connect(addr));
    let (mut sa, mut sb) = (a.handshake(), b.handshake());
    a.call(&mut sa, 1, "get_device_state");
    b.call(&mut sb, 2, "scope_get_equ_coord");
    let recs = records(&dir, 4);
    let client_of = |method: &str| recs.iter().find(|r| r["d"] == "app" && r["m"]["method"] == method).map(|r| r["c"].clone());
    let (ca, cb) = (client_of("get_device_state"), client_of("scope_get_equ_coord"));
    assert!(ca.is_some() && cb.is_some() && ca != cb, "{recs:?}");
}

#[test]
fn the_front_still_relays_when_the_recording_directory_is_unwritable() {
    let up = FakeUpstream::start();
    let (dir, flag, base) = rec_dirs(true);
    std::fs::write(&dir, "a file where the directory should be").unwrap_or_else(|_| {
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(&dir, "x").unwrap();
    });
    let mut c = Client::connect(recording_front(up.addr, &flag, &dir));
    let mut s = c.handshake();
    assert_eq!(c.call(&mut s, 10, "get_device_state")["result"], "echo:get_device_state");
}

#[test]
fn camera_events_delivered_by_the_hand_over_are_recorded_as_imager_lines() {
    let up = FakeUpstream::start();
    let (stack, view) = (camera_socket("stack"), camera_socket("view"));
    let queue = Queue::default();
    fake_camera_at("stack", up.log.clone(), stack.clone(), queue.clone(), Default::default());
    let view = fake_camera_at("view", up.log.clone(), view, Default::default(), Default::default());
    let (dir, rflag, base) = rec_dirs(true);
    let hflag = base.join("camera-handover");
    std::fs::write(&hflag, "").unwrap();
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = l.local_addr().unwrap();
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let cfg = Config {
        listen_port: addr.port(),
        upstream: up.addr,
        system: fake_system(up.log.clone()),
        classification: here.join("../system/classification.json"),
        stack_routes: here.join("stack-routes.json"),
        stack,
        view,
        handover_flag: hflag,
        record_flag: rflag,
        record_dir: dir.clone(),
        ..Default::default()
    };
    let key = Arc::new(seestar_crypto::parse_public_key(TEST_PUBLIC).unwrap());
    let opts = ServeOptions { event_poll: Duration::from_millis(40), ..Default::default() };
    std::thread::spawn(move || serve_with(l, cfg, key, opts));
    let mut c = Client::connect(addr);
    let mut s = c.handshake();
    queue.lock().unwrap().push(json!({"Event": "Exposure", "state": "start", "marker": 77}));
    let got = c.recv_sealed(&mut s);
    assert_eq!(got["Event"], "Exposure");
    let recs = records(&dir, 1);
    assert!(has(&recs, "imager", |m| m["marker"] == 77), "{recs:?}");
}

#[test]
fn with_the_hand_over_on_get_setting_has_the_camera_ranges_stock_lacks() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, true));
    let mut s = c.handshake();
    let r = c.call(&mut s, 4, "get_setting");
    assert_eq!(r["id"], 4);
    assert_eq!((r["result"]["isp_range_exp_us"].clone(), r["result"]["isp_range_gain"].clone()), (json!([30, 1000000]), json!([0, 400])));
    assert_eq!(r["result"]["wide_cam"], json!(false));
    assert_eq!(r["result"]["lang"], "en", "the rest is stock's");
}

#[test]
fn without_the_hand_over_get_setting_is_stocks_alone() {
    let up = FakeUpstream::start();
    let (stack, view) = (fake_camera("stack", up.log.clone()), fake_camera("view", up.log.clone()));
    let mut c = Client::connect(camera_front(up.addr, fake_system(up.log.clone()), &stack, &view, false));
    let mut s = c.handshake();
    let r = c.call(&mut s, 4, "get_setting");
    assert!(r["result"].get("isp_range_exp_us").is_none() && r["result"].get("isp_range_gain").is_none(), "{r}");
}

#[test]
fn many_clients_that_come_and_go_leave_both_slots_free() {
    // review R23: a client's camera worker could miss the close and never end, holding its slot for good. The window is a few instructions, so this
    // runs the open and close many times; it can fail, never prove.
    let up = FakeUpstream::start();
    let addr = front(up.addr);
    for _ in 0..300 {
        let mut c = Client::connect(addr);
        c.send(r#"{"id":1,"method":"get_verify_str"}"#);
        drop(c); // no wait for the answer: the close races the worker
    }
    let t0 = Instant::now();
    loop {
        // both slots must come back, the closes being noticed in their own time
        let (mut a, mut b) = (Client::connect(addr), Client::connect(addr));
        a.send(r#"{"id":1,"method":"get_verify_str"}"#);
        b.send(r#"{"id":1,"method":"get_verify_str"}"#);
        let (ra, rb): (Value, Value) = (serde_json::from_str(&a.recv()).unwrap(), serde_json::from_str(&b.recv()).unwrap());
        if ra.get("Event").is_none() && rb.get("Event").is_none() {
            break;
        }
        assert!(t0.elapsed() < WAIT, "a slot was never released");
        // close both before the next try: a client still open, or only just closed, holds the slot the next one asks for
        drop((a, b));
        std::thread::sleep(Duration::from_millis(50));
    }
}


#[test]
fn replies_are_counted_by_method_and_code_and_clients_as_they_come() {
    let up = FakeUpstream::start();
    let registry = freestar_telemetry::Registry::new();
    let opts = ServeOptions { metrics: Some(registry.clone()), ..Default::default() };
    let mut c = Client::connect(routed_front(up.addr, fake_system(up.log.clone()), opts));
    let mut s = c.handshake();
    assert_eq!(c.call(&mut s, 8, "pi_get_time")["code"], 0);
    assert_eq!(c.call(&mut s, 9, "made_up_41_5")["code"], 0);
    let text = registry.render();
    for want in [r#"freestar_front_replies_total{method="pi_get_time",code="0"} 1"#, r#"freestar_front_replies_total{method="other",code="0"} 1"#, "freestar_front_clients 1"] {
        assert!(text.contains(want), "{want} in:\n{text}");
    }
    assert!(!text.contains("made_up"), "{text}");
}

/// A front that takes loopback clients for phones, with its own guest-mode flag.
fn guest_front(upstream: SocketAddr, system: SocketAddr, name: &str) -> SocketAddr {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = l.local_addr().unwrap();
    let flag = std::env::temp_dir().join(format!("fs-blackbox-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&flag);
    let classification = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../system/classification.json");
    let cfg = Config { listen_port: addr.port(), upstream, system, classification, guest_fence: flag.with_extension("fence"), guest_flag: flag, ..Default::default() };
    let key = Arc::new(seestar_crypto::parse_public_key(TEST_PUBLIC).unwrap());
    std::thread::spawn(move || serve_with(l, cfg, key, ServeOptions { loopback_is_external: true, ..Default::default() }));
    addr
}

/// The reply with this id, the events before it passed over.
fn answer(c: &mut Client, s: &mut Session, req: Value) -> Value {
    let mut got = c.call_with(s, req.clone());
    while got["id"] != req["id"] {
        got = c.recv_sealed(s);
    }
    got
}

#[test]
fn a_guest_is_refused_the_controls_and_closed_when_guest_mode_goes_off() {
    let up = FakeUpstream::start();
    let addr = guest_front(up.addr, fake_system(up.log.clone()), "guest");
    let mut master = Client::connect(addr);
    let mut ms = master.handshake();
    let set = |id: u64, params: Value| json!({"id": id, "method": "set_setting", "params": params});
    assert_eq!(answer(&mut master, &mut ms, set(10, json!({"guest_mode": true})))["code"], 0);
    let mut guest = Client::connect(addr);
    // not verified yet: no role, and not listed
    let listed = answer(&mut master, &mut ms, json!({"id": 9, "method": "get_phone_list"}));
    assert_eq!(listed["result"].as_array().unwrap().len(), 1);
    let mut gs = guest.handshake();
    assert_eq!(answer(&mut guest, &mut gs, set(11, json!({"cli_uuid": "g"})))["code"], 0);
    // a third client fits in guest mode
    Client::connect(addr).ping();
    let before = up.log.lock().unwrap().len();
    assert_eq!(answer(&mut guest, &mut gs, json!({"id": 12, "method": "scope_park"}))["code"], 103);
    assert_eq!(up.log.lock().unwrap().len(), before, "nothing of it reaches a backend");
    assert_eq!(answer(&mut guest, &mut gs, json!({"id": 13, "method": "get_phone_list"}))["result"][0]["ip"], "127.0.0.1");
    // the master's other settings go on without the front's members
    assert_eq!(answer(&mut master, &mut ms, set(14, json!({"stack_dither": {"enable": false}, "cli_name": "Phone"})))["result"], "echo:set_setting");
    assert_eq!(answer(&mut master, &mut ms, set(15, json!({"guest_mode": false})))["code"], 0);
    while guest.try_recv_sealed(&mut gs, WAIT).is_some() {}
    guest.expect_closed();
}
