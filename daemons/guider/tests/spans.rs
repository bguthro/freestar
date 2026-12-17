// SPDX-License-Identifier: GPL-3.0-or-later
//! Request spans: a span per request with the method (from a fixed set), the reply code and whether it failed, and nothing a client typed.
use freestar_guider::methods::Guider;
use freestar_guider::mount::Mount;
use freestar_guider::protocol::Request;
use freestar_guider::server::{ConnInfo, Handler, Hub};
use freestar_guider::trace::Spanned;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

/// A collector that answers 200 to every request and keeps the bodies it was sent.
fn collector() -> (std::net::SocketAddr, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies: Arc<Mutex<Vec<String>>> = Default::default();
    let out = bodies.clone();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                let head = String::from_utf8_lossy(&buf[..i]).to_ascii_lowercase();
                let length: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                if buf.len() >= i + 4 + length {
                    out.lock().unwrap().push(String::from_utf8_lossy(&buf[i + 4..i + 4 + length]).to_string());
                    break;
                }
            }
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        }
    });
    (addr, bodies)
}

#[test]
fn a_request_makes_a_span_with_its_method_and_code_and_never_a_name_a_client_typed() {
    let (addr, bodies) = collector();
    let tracer = freestar_telemetry::Tracer::from_endpoint(Some(&format!("http://{addr}")), "freestar-guider", "test").unwrap();
    let guider = Arc::new(Guider::new(Arc::new(Mount::new(None)), "Seestar S50"));
    let handler = Spanned::new(guider, tracer.clone());
    let (hub, conn) = (Hub::default(), ConnInfo { id: 1, peer: "127.0.0.1".parse().unwrap() });
    let call = |m: &str| handler.call_conn(&Request { method: m.into(), id: serde_json::json!(1), params: serde_json::Value::Null }, &hub, &conn).map(|_| ());
    assert!(call("test_connection").is_ok());
    assert!(call("secret-method-typed-by-a-client").is_err());
    tracer.flush();
    let text = bodies.lock().unwrap().join("\n");
    assert!(text.contains("\"request\""), "{text}");
    assert!(text.contains("test_connection"), "{text}");
    assert!(text.contains("\"other\""), "{text}");
    assert!(!text.contains("secret-method"), "a client's text reached a span: {text}");
    let spans: Vec<serde_json::Value> = bodies.lock().unwrap().iter().flat_map(|b| {
        let v: serde_json::Value = serde_json::from_str(b).unwrap();
        v["resourceSpans"][0]["scopeSpans"][0]["spans"].as_array().unwrap().clone()
    }).collect();
    assert_eq!(spans.len(), 2);
    let failed: Vec<_> = spans.iter().filter(|s| s["status"]["code"] == 2).collect();
    assert_eq!(failed.len(), 1, "only the refused request is marked failed: {spans:?}");
}
