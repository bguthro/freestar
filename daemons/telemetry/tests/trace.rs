use freestar_telemetry::Tracer;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Seen = Arc<Mutex<Vec<(String, String, String)>>>; // path, content type, body

/// A collector that answers 200 to every POST and records what it was sent.
fn collector() -> (SocketAddr, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen: Seen = Arc::default();
    let out = seen.clone();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let (head, length) = loop {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break (String::new(), 0);
                }
                buf.extend_from_slice(&chunk[..n]);
                if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..i]).to_string();
                    let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                    while buf.len() < i + 4 + length {
                        let n = s.read(&mut chunk).unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    break (head, i + 4);
                }
            };
            if head.is_empty() {
                continue;
            }
            let body = String::from_utf8_lossy(&buf[length..]).to_string();
            let path = head.lines().next().unwrap_or("").to_string();
            let ctype = head.lines().find(|l| l.to_ascii_lowercase().starts_with("content-type:")).unwrap_or("").to_string();
            out.lock().unwrap().push((path, ctype, body));
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        }
    });
    (addr, seen)
}

fn spans(seen: &Seen) -> Vec<Value> {
    let mut all = Vec::new();
    for (_, _, body) in seen.lock().unwrap().iter() {
        let v: Value = serde_json::from_str(body).unwrap();
        for rs in v["resourceSpans"].as_array().unwrap() {
            for ss in rs["scopeSpans"].as_array().unwrap() {
                all.extend(ss["spans"].as_array().unwrap().iter().cloned());
            }
        }
    }
    all
}

#[test]
fn a_span_is_exported_as_otlp_json() {
    let (addr, seen) = collector();
    let tracer = Tracer::from_endpoint(Some(&format!("http://{addr}")), "freestar-test", "test").unwrap();
    {
        let mut root = tracer.root("frame");
        root.attr_int("frames", 3);
        root.attr_str("result", "stacked");
        let mut child = root.child("capture");
        child.error("camera failed");
    }
    tracer.flush();
    let (path, ctype, body) = seen.lock().unwrap()[0].clone();
    assert_eq!(path, "POST /v1/traces HTTP/1.1");
    assert_eq!(ctype.to_ascii_lowercase(), "content-type: application/json");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["resourceSpans"][0]["resource"]["attributes"][0], serde_json::json!({"key": "service.name", "value": {"stringValue": "freestar-test"}}));
    let all = spans(&seen);
    assert_eq!(all.len(), 2);
    let root = all.iter().find(|s| s["name"] == "frame").unwrap();
    let child = all.iter().find(|s| s["name"] == "capture").unwrap();
    assert_eq!(root["traceId"].as_str().unwrap().len(), 32);
    assert_eq!(root["spanId"].as_str().unwrap().len(), 16);
    assert_eq!(child["traceId"], root["traceId"]);
    assert_eq!(child["parentSpanId"], root["spanId"]);
    assert!(root.get("parentSpanId").is_none() || root["parentSpanId"] == "");
    let (start, end): (u64, u64) = (root["startTimeUnixNano"].as_str().unwrap().parse().unwrap(), root["endTimeUnixNano"].as_str().unwrap().parse().unwrap());
    assert!(end >= start && start > 1_600_000_000_000_000_000);
    assert!(root["attributes"].as_array().unwrap().contains(&serde_json::json!({"key": "frames", "value": {"intValue": "3"}})));
    assert!(root["attributes"].as_array().unwrap().contains(&serde_json::json!({"key": "result", "value": {"stringValue": "stacked"}})));
    assert_eq!(child["status"], serde_json::json!({"code": 2, "message": "camera failed"}));
}

#[test]
fn an_unreachable_or_stuck_collector_never_blocks_recording() {
    // A closed port.
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = closed.local_addr().unwrap();
    drop(closed);
    // A listener that accepts and never answers.
    let stuck = TcpListener::bind("127.0.0.1:0").unwrap();
    let stuck_addr = stuck.local_addr().unwrap();
    let _keep = std::thread::spawn(move || {
        let held: Vec<_> = stuck.incoming().flatten().collect();
        std::thread::sleep(Duration::from_secs(30));
        drop(held);
    });
    for addr in [dead, stuck_addr] {
        let tracer = Tracer::from_endpoint(Some(&format!("http://{addr}")), "freestar-test", "test").unwrap();
        let t = Instant::now();
        for _ in 0..5000 {
            let _s = tracer.root("frame");
        }
        assert!(t.elapsed() < Duration::from_millis(500), "recording took {:?}", t.elapsed());
        tracer.flush();
        assert!(tracer.dropped() > 0, "spans that could not be sent are counted");
    }
}

#[test]
fn only_a_plain_http_endpoint_makes_a_tracer() {
    assert!(Tracer::from_endpoint(None, "x", "test").is_none());
    for bad in ["https://x:1", "x:1", ""] {
        assert!(Tracer::from_endpoint(Some(bad), "x", "test").is_none(), "{bad}");
    }
    assert!(Tracer::from_endpoint(Some("http://127.0.0.1:1"), "x", "test").is_some());
}
