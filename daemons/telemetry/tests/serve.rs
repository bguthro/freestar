use freestar_telemetry::{serve, serve_or_warn, Registry};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

fn start() -> (SocketAddr, std::sync::Arc<Registry>) {
    let r = Registry::new();
    r.counter("freestar_t_total", "T.", &[]).add(7);
    (serve(r.clone(), "127.0.0.1:0").unwrap(), r)
}

fn ask(addr: SocketAddr, request: &str) -> String {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    s.write_all(request.as_bytes()).unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

#[test]
fn serve_answers_get_metrics_only() {
    let (addr, _r) = start();
    let ok = ask(addr, "GET /metrics HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
    assert!(ok.contains("Content-Type: text/plain; version=0.0.4"), "{ok}");
    assert!(ok.ends_with("freestar_t_total 7\n"), "{ok}");
    assert!(ask(addr, "GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
    assert!(ask(addr, "POST /metrics HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 405"));
}

#[test]
fn a_silent_client_a_huge_request_and_a_client_that_never_reads_do_not_stall_the_server() {
    let (addr, _r) = start();
    let _silent = TcpStream::connect(addr).unwrap();
    let mut huge = TcpStream::connect(addr).unwrap();
    let _ = huge.write_all(&vec![b'a'; 1 << 20]);
    let mut lazy = TcpStream::connect(addr).unwrap();
    lazy.write_all(b"GET /metrics HTTP/1.1\r\n\r\n").unwrap();
    let t = Instant::now();
    let ok = ask(addr, "GET /metrics HTTP/1.1\r\n\r\n");
    assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
    assert!(t.elapsed() < Duration::from_secs(2), "took {:?}", t.elapsed());
}

#[test]
fn no_address_means_no_listener_and_a_port_in_use_is_not_fatal() {
    let r = Registry::new();
    assert_eq!(serve_or_warn(r.clone(), None, "test"), None);
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = taken.local_addr().unwrap().to_string();
    assert_eq!(serve_or_warn(r.clone(), Some(&addr), "test"), None);
    assert!(serve_or_warn(r, Some("127.0.0.1:0"), "test").is_some());
}

#[test]
fn clients_that_drip_a_byte_at_a_time_cannot_use_up_every_slot() {
    let (addr, _r) = start();
    let drippers: Vec<_> = (0..20)
        .map(|_| {
            std::thread::spawn(move || {
                let mut s = TcpStream::connect(addr).unwrap();
                for _ in 0..20 {
                    if s.write_all(b"G").is_err() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(300));
                }
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(200));
    let t = Instant::now();
    let mut answered = false;
    while t.elapsed() < Duration::from_millis(3500) && !answered {
        answered = ask(addr, "GET /metrics HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 200");
    }
    assert!(answered, "a real scrape is answered while slow clients drip");
    for d in drippers {
        let _ = d.join();
    }
}
