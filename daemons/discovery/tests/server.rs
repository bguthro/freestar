// SPDX-License-Identifier: GPL-3.0-or-later
//! The responder over real loopback UDP sockets, with fake sources.
use freestar_discovery::host::{HostSources, Paths, Sources};
use freestar_discovery::protocol::Fields;
use freestar_discovery::server::{bind, spawn, Running, MAX_REPLIES_PER_DATAGRAM};
use serde_json::Value;
use std::net::UdpSocket;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Fake(Mutex<Fields>);
impl Sources for Fake {
    fn read_fields(&self) -> Fields {
        self.0.lock().unwrap().clone()
    }
}

fn fields() -> Fields {
    Fields {
        sn: Some("SN123456".into()),
        product_model: Some("Seestar S50".into()),
        ssid: Some("S50_SN123456".into()),
        is_verified: true,
        tcp_client_num: Some(1),
        ..Fields::default()
    }
}

fn start(f: Fields) -> (Running, Arc<Fake>) {
    let fake = Arc::new(Fake(Mutex::new(f)));
    let sock = bind("127.0.0.1:0".parse().unwrap()).unwrap();
    (spawn(sock, fake.clone()).unwrap(), fake)
}

fn client() -> UdpSocket {
    let c = UdpSocket::bind("127.0.0.1:0").unwrap();
    c.set_read_timeout(Some(Duration::from_millis(600))).unwrap();
    c
}

fn recv(c: &UdpSocket) -> Option<(Vec<u8>, std::net::SocketAddr)> {
    let mut buf = vec![0u8; 65_535];
    let (n, from) = c.recv_from(&mut buf).ok()?;
    buf.truncate(n);
    Some((buf, from))
}

const SCAN: &[u8] = b"{\"id\":7,\"method\":\"scan_iscope\",\"params\":\"\"}\r\n";

#[test]
fn answers_a_scan() {
    let (srv, _f) = start(fields());
    let c = client();
    c.send_to(SCAN, srv.addr).unwrap();
    let (body, from) = recv(&c).expect("a reply");
    assert_eq!(from, srv.addr, "the reply comes from the listening socket");
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["result"]["sn"], "SN123456");
    assert_eq!(v["method"], "scan_iscope");
    assert_eq!(v["code"], 0);
    assert_eq!(v["id"], 7);
}

#[test]
fn no_reply_without_terminator() {
    let (srv, _f) = start(fields());
    let c = client();
    c.send_to(br#"{"id":7,"method":"scan_iscope","params":""}"#, srv.addr).unwrap();
    assert!(recv(&c).is_none());
}

#[test]
fn no_reply_for_unknown_method() {
    let (srv, _f) = start(fields());
    let c = client();
    c.send_to(b"{\"id\":1,\"method\":\"get_device_state\"}\n", srv.addr).unwrap();
    assert!(recv(&c).is_none());
    // and it still answers afterwards
    c.send_to(SCAN, srv.addr).unwrap();
    assert!(recv(&c).is_some());
}

#[test]
fn two_lines_two_replies() {
    let (srv, _f) = start(fields());
    let c = client();
    let two = [SCAN, SCAN].concat();
    c.send_to(&two, srv.addr).unwrap();
    assert!(recv(&c).is_some());
    assert!(recv(&c).is_some());
    assert!(recv(&c).is_none());
}

#[test]
fn reply_goes_to_the_latest_sender() {
    let (srv, _f) = start(fields());
    let (a, b) = (client(), client());
    a.send_to(b"{\"id\":9,\"method\":\"scan_", srv.addr).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    b.send_to(b"iscope\"}\n", srv.addr).unwrap();
    assert!(recv(&b).is_some(), "the completing sender gets the reply");
    assert!(recv(&a).is_none());
}

#[test]
fn no_sn_no_reply() {
    let (srv, _f) = start(Fields { sn: None, ..fields() });
    let c = client();
    c.send_to(SCAN, srv.addr).unwrap();
    assert!(recv(&c).is_none());
}

#[test]
fn reply_is_one_datagram_without_lf() {
    let (srv, _f) = start(fields());
    let c = client();
    c.send_to(SCAN, srv.addr).unwrap();
    let (body, _) = recv(&c).unwrap();
    assert!(!body.contains(&b'\n') && *body.last().unwrap() == b'}');
    assert!(recv(&c).is_none(), "exactly one datagram");
}

#[test]
fn survives_send_error() {
    let (srv, _f) = start(fields());
    // Port 0 cannot be answered; the loop must carry on.
    let raw = UdpSocket::bind("127.0.0.1:0").unwrap();
    drop(raw);
    let c = client();
    c.send_to(SCAN, srv.addr).unwrap();
    assert!(recv(&c).is_some());
}

#[test]
fn bind_fails_when_port_is_held() {
    let first = bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = first.local_addr().unwrap();
    assert!(bind(addr).is_err(), "the port must never be shared");
}

#[test]
fn fields_are_read_per_request() {
    let (srv, fake) = start(fields());
    let c = client();
    c.send_to(SCAN, srv.addr).unwrap();
    let v1: Value = serde_json::from_slice(&recv(&c).unwrap().0).unwrap();
    assert_eq!(v1["result"]["tcp_client_num"], 1);
    fake.0.lock().unwrap().tcp_client_num = Some(2);
    c.send_to(SCAN, srv.addr).unwrap();
    let v2: Value = serde_json::from_slice(&recv(&c).unwrap().0).unwrap();
    assert_eq!(v2["result"]["tcp_client_num"], 2);
}

#[test]
fn tiny_lines_in_one_datagram_are_capped() {
    let (srv, _f) = start(fields());
    let c = client();
    // 200 valid 5+ byte scan lines in one datagram: at most MAX_REPLIES_PER_DATAGRAM answers.
    let many: Vec<u8> = (0..200).flat_map(|_| SCAN.to_vec()).collect();
    c.send_to(&many, srv.addr).unwrap();
    let mut n = 0;
    while recv(&c).is_some() {
        n += 1;
    }
    assert_eq!(n, MAX_REPLIES_PER_DATAGRAM);
}

#[test]
fn replies_never_carry_the_wifi_passphrase_or_files_contents() {
    let dir = std::env::temp_dir().join(format!("fsd-srv-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let put = |n: &str, b: &str| {
        let p = dir.join(n);
        std::fs::write(&p, b).unwrap();
        p
    };
    let paths = Paths {
        license: put("lic", r#"{"sn":"AB12CD34","cpuId":"deadbeefcafe"}"#),
        ap_conf: put("ap", "ssid=S50_AB12CD34\nwpa_passphrase=topsecretpass\nwpa_key_mgmt=WPA-PSK\n"),
        bssid: put("mac", "aa:bb:cc:dd:ee:ff\n"),
        settings_xml: put("xml", "<setting2><imager></imager></setting2>"),
        tcp: put("tcp", "hdr\n"),
        tcp6: put("tcp6", "hdr\n"),
        device_tree: put("dt", "ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)\0"),
        models: put("models", r#"[{"match":"ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)","exact":true,"fields":{"product_model":"Seestar S50","can_star_mode_sel_cam":false}}]"#),
    };
    let sock = bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let srv = spawn(sock, Arc::new(HostSources::with_logger(paths, Box::new(|_| {})))).unwrap();
    let c = client();
    c.send_to(SCAN, srv.addr).unwrap();
    let body = String::from_utf8(recv(&c).unwrap().0).unwrap();
    assert!(!body.contains("topsecretpass") && !body.contains("wpa_passphrase") && !body.contains("deadbeefcafe"), "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["result"]["sn"], "AB12CD34");
    assert_eq!(v["result"]["ssid"], "S50_AB12CD34");
    assert_eq!(v["result"]["product_model"], "Seestar S50");
    assert_eq!(v["result"]["connect_lock"], false);
    assert!(v["result"].get("password").is_none());
    drop(srv);
    let _ = std::fs::remove_dir_all(&dir);
}
