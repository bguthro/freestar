// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::mount::{Serial, StreamSerial};
use crate::protocol::Request;
use serde_json::json;
use std::io::Read;
use std::os::unix::net::UnixStream;

/// A mount that records what it is sent and can be told to speak.
fn mount() -> (Arc<Mount>, UnixStream, Arc<Mutex<Vec<u8>>>) {
    let (a, b) = UnixStream::pair().unwrap();
    let got = Arc::new(Mutex::new(Vec::new()));
    let (g, mut r) = (got.clone(), b.try_clone().unwrap());
    std::thread::spawn(move || {
        let mut buf = [0u8; 64];
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                return;
            }
            g.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    (Arc::new(Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_millis(300))), b, got)
}

fn raw(m: Arc<Mount>, adm: Admission) -> (RawRunning, Arc<Bridge>) {
    let br = Bridge::new(m, adm);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    (spawn_raw(l, br.clone(), 4).unwrap(), br)
}

fn wait_for(mut f: impl FnMut() -> bool) -> bool {
    for _ in 0..100 {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn client_bytes_reach_the_line_and_line_bytes_reach_every_client() {
    let (m, mut line, got) = mount();
    let (srv, br) = raw(m, Admission::Open);
    let mut c1 = TcpStream::connect(srv.addr).unwrap();
    let mut c2 = TcpStream::connect(srv.addr).unwrap();
    assert!(wait_for(|| br.client_count() == 2));
    c1.write_all(b":GVT#").unwrap();
    assert!(wait_for(|| got.lock().unwrap().as_slice() == b":GVT#"));
    line.write_all(b"HELLO#").unwrap();
    for c in [&mut c1, &mut c2] {
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buf = [0u8; 6];
        c.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"HELLO#");
    }
}

#[test]
fn the_driver_still_gets_its_replies_while_a_bridge_client_is_connected() {
    let (a, mut b) = UnixStream::pair().unwrap();
    std::thread::spawn(move || {
        let mut buf = [0u8; 32];
        while let Ok(n) = b.read(&mut buf) {
            if n == 0 {
                return;
            }
            if &buf[..n] == b":GU#" {
                std::thread::sleep(Duration::from_millis(80));
                let _ = b.write_all(b"n01#");
            }
        }
    });
    let m = Arc::new(Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_secs(2)));
    let (srv, br) = raw(m.clone(), Admission::Open);
    let _c = TcpStream::connect(srv.addr).unwrap();
    assert!(wait_for(|| br.client_count() == 1));
    for _ in 0..5 {
        assert_eq!(m.status().unwrap(), "n01", "the reader thread must not steal the reply");
    }
}

#[test]
fn signed_admission_fails_closed() {
    let (m, _line, _got) = mount();
    let (srv, br) = raw(m, Admission::Signed);
    let mut c = TcpStream::connect(srv.addr).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut buf = [0u8; 1];
    assert!(matches!(c.read(&mut buf), Ok(0) | Err(_)));
    assert_eq!(br.client_count(), 0);
}

#[test]
fn a_client_over_the_cap_is_refused() {
    let (m, _line, _got) = mount();
    let br = Bridge::new(m, Admission::Open);
    let srv = spawn_raw(TcpListener::bind("127.0.0.1:0").unwrap(), br.clone(), 1).unwrap();
    let _c1 = TcpStream::connect(srv.addr).unwrap();
    assert!(wait_for(|| br.client_count() == 1));
    let mut c2 = TcpStream::connect(srv.addr).unwrap();
    c2.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut buf = [0u8; 1];
    assert!(matches!(c2.read(&mut buf), Ok(0) | Err(_)));
}

fn ctl(c: &Control, method: &str, params: Value) -> Result<Success, Failure> {
    c.call(&Request { method: method.into(), id: json!(1), params }, &Hub::default())
}

#[test]
fn set_settings_checks_the_shape_and_always_answers_zero() {
    let (m, _l, _g) = mount();
    let br = Bridge::new(m, Admission::Open);
    let c = Control(br.clone());
    assert_eq!(ctl(&c, "set_settings", json!({"setting":{"baudrate":9600}})).unwrap().result, "0");
    assert_eq!(br.settings().baudrate, 9600);
    assert_eq!(br.settings().word_size, 8, "an absent member keeps its value");
    assert_eq!(ctl(&c, "set_settings", json!([{"setting":{"parity":"even","stop_bits":-1}}])).unwrap().result, "0");
    assert_eq!(br.settings().parity, 0, "a string parity is ignored");
    assert_eq!(ctl(&c, "set_settings", json!({"setting":5})).unwrap_err().0, 107);
    assert_eq!(ctl(&c, "set_settings", json!(null)).unwrap_err().0, 107);
    assert_eq!(br.unapplied.lock().unwrap().len(), 1, "the one real change was stored but not applied");
}

#[test]
fn disconnect_closes_the_line_and_it_reopens_on_the_next_write() {
    let opened = Arc::new(Mutex::new(Vec::<UnixStream>::new()));
    let o = opened.clone();
    let opener: crate::mount::Opener = Box::new(move || {
        let (a, b) = UnixStream::pair()?;
        o.lock().unwrap().push(b);
        Ok(Box::new(StreamSerial(a)) as Box<dyn Serial>)
    });
    let m = Arc::new(Mount::new(None).with_opener(opener));
    let c = Control(Bridge::new(m.clone(), Admission::Open));
    m.bridge_write(b"x").unwrap();
    assert_eq!(opened.lock().unwrap().len(), 1);
    assert_eq!(ctl(&c, "disconnect", Value::Null).unwrap().result, "0");
    assert_eq!(ctl(&c, "disconnect", Value::Null).unwrap().result, "0", "always 0, even twice");
    m.bridge_write(b"y").unwrap();
    assert_eq!(opened.lock().unwrap().len(), 2);
    assert_eq!(ctl(&c, "nope", Value::Null).unwrap_err().0, 103);
}

#[test]
fn a_client_that_hangs_up_frees_its_slot_even_if_the_mount_never_speaks() {
    // review: slots were only freed when a later broadcast failed, and the mount speaks only when spoken to
    let (m, _line, _got) = mount();
    let br = Bridge::new(m, Admission::Open);
    let srv = spawn_raw(TcpListener::bind("127.0.0.1:0").unwrap(), br.clone(), 2).unwrap();
    for _ in 0..4 {
        let c = TcpStream::connect(srv.addr).unwrap();
        assert!(wait_for(|| br.client_count() == 1));
        drop(c);
        assert!(wait_for(|| br.client_count() == 0), "the slot was not freed");
    }
}
