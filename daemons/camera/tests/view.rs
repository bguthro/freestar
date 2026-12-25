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
    let server = std::thread::spawn(move || server::serve(&listener, h2, s2, Default::default()));
    let svc = ViewService::new(
        hub,
        Box::new(|_| {
            let mut n = 0u16;
            let source: Source = Box::new(move |_| {
                n += 1;
                std::thread::sleep(Duration::from_millis(20));
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![0x0100 + n; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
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
    // header words 24 to 29 of a live frame are `03e8 0001 ffff`, as every one of stock's was on the unit (2026-12-22)
    let words = |h: &[u8]| h[24..30].to_vec();
    assert_eq!(words(&h), [0x03, 0xe8, 0, 1, 0xff, 0xff]);
    let (h2, _) = reply(&mut c);
    assert_eq!((h2[14], words(&h2)), (2, words(&h)), "no frame is numbered");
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
    let server = std::thread::spawn(move || server::serve(&listener, h2, s2, Default::default()));
    let mut c = TcpStream::connect(addr).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let _ = c.write_all(&vec![b'a'; 200_000]);
    let mut b = [0u8; 1];
    assert!(matches!(c.read(&mut b), Ok(0) | Err(_)), "closed without an answer");
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
}

#[test]
fn the_stacked_picture_is_sent_as_a_zip_when_there_is_one() {
    let file = std::env::temp_dir().join(format!("freestar-view-stacked-{}.rgb", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (s2, f2) = (stop.clone(), file.clone());
    let server = std::thread::spawn(move || server::serve(&listener, Arc::new(Hub::default()), s2, f2));
    let mut c = TcpStream::connect(addr).unwrap();
    c.write_all(b"{\"id\":23,\"method\":\"get_stacked_img\"}\r\n").unwrap();
    let (h, d) = reply(&mut c);
    assert_eq!((h[14], &d[..]), (1, &b"there is no image now"[..]), "an error text (dataType 1), as stock answers with nothing stacked");
    // two pixels, one row
    let rgb = [1u8, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0];
    std::fs::write(&file, [&[2u8, 0, 1, 0][..], &rgb].concat()).unwrap();
    c.write_all(b"{\"id\":23,\"method\":\"get_stacked_img\"}\r\n").unwrap();
    let (h, d) = reply(&mut c);
    // The app shows the stack from this header (seestar-spec, image sockets, reply framing): byte 14 is the data type, 3 for a
    // zip that it must inflate first; byte 13 the pixel type, 5 for six bytes a pixel (RGB, 16 bits each); bytes 26 to 27 say
    // whether to debayer, which a color picture must not ask for. Sent as a plain two-byte frame (types 2 and 1, as it was until
    // 2026-12-24) the app drew the first third of the zip as a grey picture three times too large (seen on a unit).
    assert_eq!((h[13], h[14], h[15], &h[16..20]), (5, 3, 23, &[0u8, 2, 0, 1][..]), "a zip of 6-byte pixels, the request's id, width and height");
    assert_eq!(&h[26..28], &[0u8, 0], "nothing to debayer");
    assert_eq!(&d[..4], b"PK\x03\x04");
    assert_eq!(&d[30..38], b"raw_data");
    assert_eq!(&d[38..38 + rgb.len()], rgb);
    // the words after the data must parse as a zip: the central directory and its end
    assert_eq!(&d[38 + rgb.len()..42 + rgb.len()], b"PK\x01\x02");
    assert_eq!(&d[d.len() - 22..d.len() - 18], b"PK\x05\x06");
    // the sizes the format fixes: a 30-byte local header, a 46-byte directory entry, a 22-byte end, the name in the first two
    assert_eq!(d.len(), 30 + 8 + rgb.len() + 46 + 8 + 22);
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
    std::fs::remove_file(&file).unwrap();
}

/// The app asks `get_current_img` when a view opens (seen on a unit through a pass-through on stock's socket, 2026-12-24: four
/// times in a preview); stock answers with the current preview frame. Unanswered (`unknown mothod`) the app had no picture to
/// start from. The answer is the frame last sent to the stream, as a plain frame under the request's own id.
#[test]
fn get_current_img_answers_with_the_last_live_frame() {
    let hub = Arc::new(Hub::default());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (h2, s2) = (hub.clone(), stop.clone());
    let server = std::thread::spawn(move || server::serve(&listener, h2, s2, Default::default()));
    let mut c = TcpStream::connect(addr).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    c.write_all(b"{  \"id\" : 20,  \"method\" : \"get_current_img\"}\r\n").unwrap();
    let (h, d) = reply(&mut c);
    assert_eq!((h[14], h[15], &d[..]), (1, 20, &b"there is no image now"[..]), "no frame yet: stock's error text");
    hub.broadcast(Arc::new(freestar_camera::view::hub::Frame { width: 2, height: 1, words: vec![0x0102, 0x0304] }));
    c.write_all(b"{  \"id\" : 20,  \"method\" : \"get_current_img\"}\r\n").unwrap();
    let (h, d) = reply(&mut c);
    assert_eq!((h[13], h[14], h[15], &h[16..20]), (1, 2, 20, &[0u8, 2, 0, 1][..]), "a plain frame of 2-byte pixels, the request's id");
    assert_eq!(&h[26..28], &[0u8, 1], "a mosaic to debayer");
    assert_eq!(d, [0x02, 0x01, 0x04, 0x03]);
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
}

#[test]
fn past_four_image_connections_the_oldest_is_dropped() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let server = std::thread::spawn(move || server::serve(&listener, Arc::new(Hub::default()), s2, Default::default()));
    let hello = |c: &mut TcpStream| {
        c.write_all(b"{\"id\":2,\"method\":\"test_connection\"}\r\n").unwrap();
        assert_eq!(reply(c).1, b"server connected!");
    };
    let mut clients: Vec<TcpStream> = (0..5)
        .map(|_| {
            let mut c = TcpStream::connect(addr).unwrap();
            c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            hello(&mut c);
            c
        })
        .collect();
    assert_eq!(clients[0].read(&mut [0u8; 1]).unwrap(), 0, "the first was closed");
    for c in &mut clients[1..] {
        hello(c);
    }
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
}

#[test]
fn short_connections_that_come_and_go_do_not_cut_the_client_that_is_streaming() {
    // review R14: every accepted socket stayed in the server's list after it closed, so the fifth connection counted five clients and the
    // server shut down the oldest, the only live one: the app's stream
    use freestar_camera::view::hub::Frame;
    let hub = Arc::new(Hub::default());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (h2, s2) = (hub.clone(), stop.clone());
    let server = std::thread::spawn(move || server::serve(&listener, h2, s2, Default::default()));
    let mut a = TcpStream::connect(addr).unwrap();
    a.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    a.write_all(b"{\"id\":21,\"method\":\"begin_streaming\"}\r\n").unwrap();
    let (_, d) = reply(&mut a);
    assert_eq!(&d[..], b"done");
    for _ in 0..6 {
        let mut c = TcpStream::connect(addr).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        c.write_all(b"{\"id\":2,\"method\":\"test_connection\"}\r\n").unwrap();
        let _ = reply(&mut c);
    }
    std::thread::sleep(Duration::from_millis(300)); // the server sees the closes
    hub.broadcast(Arc::new(Frame { width: 4, height: 2, words: vec![7; 8] }));
    let (h, d) = reply(&mut a);
    assert_eq!((h[14], d.len()), (2, 16), "the streaming client was cut off, or got no picture");
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
}

#[test]
fn a_stop_and_an_immediate_begin_leave_one_sender_so_a_frame_is_sent_once() {
    // review R22: the old sender looked at the one flag the new begin had set again, so two threads sent every picture
    use freestar_camera::view::hub::Frame;
    let hub = Arc::new(Hub::default());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (h2, s2) = (hub.clone(), stop.clone());
    let server = std::thread::spawn(move || server::serve(&listener, h2, s2, Default::default()));
    let mut c = TcpStream::connect(addr).unwrap();
    c.set_read_timeout(Some(Duration::from_millis(700))).unwrap();
    c.write_all(b"{\"id\":21,\"method\":\"begin_streaming\"}\r\n").unwrap();
    let _ = reply(&mut c);
    std::thread::sleep(Duration::from_millis(100)); // the first sender is waiting for a frame
    c.write_all(b"{\"id\":22,\"method\":\"stop_streaming\"}\r\n{\"id\":23,\"method\":\"begin_streaming\"}\r\n").unwrap();
    for _ in 0..2 {
        let _ = reply(&mut c);
    }
    hub.broadcast(Arc::new(Frame { width: 4, height: 2, words: vec![7; 8] }));
    let mut images = 0;
    let mut h = [0u8; 80];
    while c.read_exact(&mut h).is_ok() {
        let size = u32::from_be_bytes([h[6], h[7], h[8], h[9]]) as usize;
        let mut d = vec![0u8; size];
        c.read_exact(&mut d).unwrap();
        images += usize::from(h[14] == 2);
    }
    assert_eq!(images, 1, "the frame went out {images} times");
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
}

