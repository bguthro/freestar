//! The 4800 socket end to end on loopback with a fake camera: a client that follows the stock protocol.

use freestar_camera::frame::{RawFrame, SENSOR_HEIGHT, SENSOR_WIDTH};
use freestar_camera::view::control::{Source, ViewService};
use freestar_camera::view::encode::EncodeError;
use freestar_camera::view::video::VideoHub;
use freestar_camera::view::{hub::Hub, server};
use serde_json::json;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn reply(s: &mut TcpStream) -> ([u8; 80], Vec<u8>) {
    let mut h = [0u8; 80];
    s.read_exact(&mut h).unwrap();
    let size = u32::from_be_bytes([h[6], h[7], h[8], h[9]]) as usize;
    let mut d = vec![0u8; size];
    s.read_exact(&mut d).unwrap();
    (h, d)
}

#[test]
fn a_client_gets_done_then_frames_in_stocks_framing_until_it_stops_the_stream() {
    let hub = Arc::new(Hub::default());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (h2, s2) = (hub.clone(), stop.clone());
    let server = std::thread::spawn(move || server::serve(&listener, h2, s2));
    let svc = ViewService::new(
        hub,
        Box::new(|_| {
            let mut n = 0u16;
            let source: Source = Box::new(move |_| {
                n += 1;
                std::thread::sleep(Duration::from_millis(20));
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![0x0100 + n; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize] })
            });
            Ok(source)
        }),
        Arc::new(VideoHub::default()),
        Box::new(|_, _| Err(EncodeError::Open)),
    );

    let mut c = TcpStream::connect(addr).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    c.write_all(b"{\"id\":2,\"method\":\"test_connection\"}\r\n").unwrap();
    let (h, d) = reply(&mut c);
    assert_eq!((&d[..], h[15], h[14]), (&b"server connected!"[..], 2, 0));
    c.write_all(b"{\"id\":21,\"method\":\"begin_streaming\"}\r\n").unwrap();
    let (h, d) = reply(&mut c);
    assert_eq!((&d[..], h[15]), (&b"done"[..], 21));
    assert_eq!(svc.call("iscope_start_view", &json!({"mode": "star"}), 1)["code"], 0);
    let (h, d) = reply(&mut c);
    assert_eq!(h[14], 2, "an image");
    assert_eq!(h[15], 21, "carries the begin_streaming id");
    assert_eq!((u16::from_be_bytes([h[16], h[17]]), u16::from_be_bytes([h[18], h[19]])), (1080, 1920));
    assert_eq!(d.len(), 1080 * 1920 * 2);
    assert_eq!((h[10], h[11]), (d[0], d[d.len() - 1]), "first and last payload bytes are in the header");
    c.write_all(b"{\"id\":22,\"method\":\"stop_streaming\"}\r\n").unwrap();
    // Frames already on the way may precede the answer.
    loop {
        let (h, d) = reply(&mut c);
        if h[14] != 2 {
            assert_eq!((&d[..], h[15]), (&b"done"[..], 22));
            break;
        }
    }
    c.write_all(b"{\"id\":5,\"method\":\"bogus\"}\r\n").unwrap();
    let (h, d) = reply(&mut c);
    assert_eq!((h[14], &d[..]), (1, &b"unknown mothod"[..]));
    svc.shutdown();
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
}

#[test]
fn an_over_long_line_closes_the_connection() {
    let hub = Arc::new(Hub::default());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (h2, s2) = (hub, stop.clone());
    let server = std::thread::spawn(move || server::serve(&listener, h2, s2));
    let mut c = TcpStream::connect(addr).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let _ = c.write_all(&vec![b'a'; 200_000]);
    let mut b = [0u8; 1];
    assert!(matches!(c.read(&mut b), Ok(0) | Err(_)), "closed without an answer");
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
}
