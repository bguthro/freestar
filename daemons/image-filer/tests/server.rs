mod common;
use common::*;
use freestar_image_filer::server::{bind, Options};
use std::io::{Read, Write};
use std::time::Duration;

const TEST_CONNECTION: &str = r#"{"id":1,"method":"test_connection"}"#;

#[test]
fn test_connection_roundtrip_bytes() {
    let d = Dir::new();
    let r = start(&d.0, Options::default());
    let mut s = connect(&r);
    let (h, p) = ask(&mut s, TEST_CONNECTION);
    assert_eq!(p, b"server connected!");
    assert_eq!(&h[..6], &[0x03, 0xC3, 0, 2, 0, 80]);
    assert_eq!(&h[6..10], &17u32.to_be_bytes());
    assert_eq!((h[10], h[11], h[13], h[14], h[15]), (b's', b'!', 0, 0, 1));
}

#[test]
fn several_requests_in_order_on_one_connection() {
    let d = Dir::new();
    let r = start(&d.0, Options::default());
    let mut s = connect(&r);
    let mut batch = String::new();
    for id in 1..=5 {
        batch.push_str(&format!("{{\"id\":{id},\"method\":\"test_connection\"}}\n"));
    }
    s.write_all(batch.as_bytes()).unwrap();
    for id in 1..=5u8 {
        let (h, p) = read_reply(&mut s);
        assert_eq!((h[15], p.as_slice()), (id, b"server connected!".as_slice()));
    }
}

#[test]
fn split_request_across_writes() {
    let d = Dir::new();
    let r = start(&d.0, Options::default());
    let mut s = connect(&r);
    for part in [&TEST_CONNECTION[..7], &TEST_CONNECTION[7..20], &TEST_CONNECTION[20..], "\r\n"] {
        s.write_all(part.as_bytes()).unwrap();
        s.flush().unwrap();
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(read_reply(&mut s).1, b"server connected!");
}

#[test]
fn idle_client_closed_after_timeout() {
    let d = Dir::new();
    let r = start(&d.0, quick(150, false, 16));
    let mut s = connect(&r);
    assert!(closed_within(&mut s, Duration::from_secs(3)), "an idle connection stays open");
}

#[test]
fn loopback_is_exempt_from_idle_close_when_asked() {
    let d = Dir::new();
    let r = start(&d.0, quick(150, true, 16));
    let mut s = connect(&r);
    assert!(!closed_within(&mut s, Duration::from_millis(600)), "an exempt loopback connection was closed");
    assert_eq!(ask(&mut s, TEST_CONNECTION).1, b"server connected!");
}

#[test]
fn an_active_connection_is_not_idle() {
    let d = Dir::new();
    let r = start(&d.0, quick(300, false, 16));
    let mut s = connect(&r);
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(ask(&mut s, TEST_CONNECTION).1, b"server connected!");
    }
}

#[test]
fn connection_cap_refuses_the_17th() {
    let d = Dir::new();
    let r = start(&d.0, quick(60_000, false, 16));
    let mut held: Vec<_> = (0..16).map(|_| connect(&r)).collect();
    for s in held.iter_mut() {
        assert_eq!(ask(s, TEST_CONNECTION).1, b"server connected!");
    }
    let mut extra = connect(&r);
    assert!(closed_within(&mut extra, Duration::from_secs(3)), "the 17th connection was served");
    // one goes away and a new one is accepted
    drop(held.pop());
    std::thread::sleep(Duration::from_millis(200));
    let mut again = connect(&r);
    assert_eq!(ask(&mut again, TEST_CONNECTION).1, b"server connected!");
}

#[test]
fn unknown_method_and_malformed_replies() {
    let d = Dir::new();
    let r = start(&d.0, Options::default());
    let mut s = connect(&r);
    let (h, p) = ask(&mut s, r#"{"id":7,"method":"nope"}"#);
    assert_eq!((p.as_slice(), h[14], h[15]), (b"unknown mothod".as_slice(), 1, 7));
    assert_eq!(ask(&mut s, "this is not json at all").1, b"can't parse");
    assert_eq!(ask(&mut s, r#"{"method":"test_connection"}"#).1, b"can't find id field");
    assert_eq!(ask(&mut s, r#"{"id":1}"#).1, b"can't find method field");
    s.write_all(b"ab\r\n").unwrap(); // a line of 4 bytes or fewer gets no reply at all
    assert_eq!(ask(&mut s, TEST_CONNECTION).1, b"server connected!", "the next request answers first, nothing else is queued");
}

#[test]
fn bind_fails_when_port_held() {
    let first = bind("127.0.0.1:0").unwrap();
    let port = first.local_addr().unwrap().port();
    assert!(bind(&format!("127.0.0.1:{port}")).is_err());
}

#[test]
fn slow_reader_does_not_block_others() {
    let d = Dir::new();
    d.write("MyWorks/big.bin", &vec![7u8; 20 * 1024 * 1024]);
    let r = start(&d.0, Options::default());
    let mut slow = connect(&r);
    slow.write_all(b"{\"id\":1,\"method\":\"get_img_file\",\"params\":{\"name\":\"MyWorks/big.bin\"}}\r\n").unwrap();
    // never reads: the server's send blocks on this connection only
    std::thread::sleep(Duration::from_millis(200));
    let mut other = connect(&r);
    assert_eq!(ask(&mut other, TEST_CONNECTION).1, b"server connected!");
    // and the slow one can still read everything afterwards
    let (_, p) = read_reply(&mut slow);
    assert_eq!(p.len(), 20 * 1024 * 1024);
}

#[test]
fn file_shrinking_mid_stream_closes_the_connection() {
    let d = Dir::new();
    let p = d.write("MyWorks/big.bin", &vec![7u8; 20 * 1024 * 1024]);
    let r = start(&d.0, Options::default());
    let mut s = connect(&r);
    s.write_all(b"{\"id\":1,\"method\":\"get_img_file\",\"params\":{\"name\":\"MyWorks/big.bin\"}}\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(300)); // the server has filled the socket buffers and is blocked
    std::fs::OpenOptions::new().write(true).open(&p).unwrap().set_len(1000).unwrap();
    let mut h = vec![0u8; 80];
    s.read_exact(&mut h).unwrap();
    let promised = u32::from_be_bytes([h[6], h[7], h[8], h[9]]) as usize;
    let mut got = Vec::new();
    if let Err(e) = s.read_to_end(&mut got) {
        assert!(!matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut), "the server stalled instead of closing: {e}");
    }
    assert!(got.len() < promised, "the server sent {} of {promised} bytes and pretended all was well", got.len());
}
