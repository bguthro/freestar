//! The stream's RTSP server: one path, RTP interleaved on the same connection (the app uses nothing else).

use super::rtp::{packetize, PAYLOAD_TYPE};
use super::video::VideoHub;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_CLIENTS: usize = 2;
const MAX_LINE: u64 = 4096;
const MAX_HEADERS: usize = 32;
/// How long a DESCRIBE waits for the encoder's first key unit: a restarted stream (a zoom) shows it a whole exposure after the
/// restart, and a very dark scene runs at the 1 s maximum (1.9 s was measured on the unit), so this is three of those.
const FIRST_UNIT: Duration = Duration::from_secs(6);
/// A client that has not started playing may be silent this long; one that takes nothing this long while playing is gone.
const IDLE: Duration = Duration::from_secs(10);
const SESSION: &str = "f5ee57a5";

/// Serves until `stop`. At most `MAX_CLIENTS`; a further connection is closed at once.
pub fn serve(listener: &TcpListener, hub: Arc<VideoHub>, stop: Arc<AtomicBool>) {
    let _ = listener.set_nonblocking(true);
    let clients = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::SeqCst) {
        let Ok((conn, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        if clients.fetch_add(1, Ordering::SeqCst) >= MAX_CLIENTS {
            clients.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let (hub, held) = (hub.clone(), clients.clone());
        let spawned = std::thread::Builder::new().name("rtsp-client".into()).spawn(move || {
            client(conn, &hub);
            held.fetch_sub(1, Ordering::SeqCst);
        });
        if spawned.is_err() {
            clients.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

struct Request {
    method: String,
    path: String,
    cseq: String,
    transport: String,
}

/// One line of at most `MAX_LINE` bytes, without its end; None at the end of the stream or for a longer line.
fn line(r: &mut BufReader<TcpStream>) -> Option<String> {
    let mut out = String::new();
    r.by_ref().take(MAX_LINE).read_line(&mut out).ok()?;
    out.ends_with('\n').then(|| out.trim_end().to_owned())
}

/// The next request, skipping the client's interleaved (RTCP) frames; None ends the connection.
/// The most of a request's body that is read; more ends the connection.
const MAX_BODY: u64 = 4096;

fn request(r: &mut BufReader<TcpStream>) -> Option<Request> {
    while r.fill_buf().ok()?.first() == Some(&b'$') {
        let mut head = [0u8; 4];
        r.read_exact(&mut head).ok()?;
        let len = u64::from(u16::from_be_bytes([head[2], head[3]]));
        std::io::copy(&mut r.by_ref().take(len), &mut std::io::sink()).ok()?;
    }
    let first = line(r)?;
    let mut parts = first.split(' ');
    let (method, url) = (parts.next()?.to_owned(), parts.next()?);
    let path = url.strip_prefix("rtsp://").and_then(|u| u.find('/').map(|i| u[i..].trim_end_matches('/').to_owned())).unwrap_or_default();
    let mut request = Request { method, path, cseq: String::new(), transport: String::new() };
    let mut body = 0u64;
    for _ in 0..MAX_HEADERS {
        let header = line(r)?;
        if header.is_empty() {
            // a body (a keep-alive's parameters, say) is part of this request, not the start of the next
            std::io::copy(&mut r.by_ref().take(body.min(MAX_BODY)), &mut std::io::sink()).ok()?;
            return Some(request);
        }
        if let Some((name, value)) = header.split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "cseq" => request.cseq = value.trim().to_owned(),
                "transport" => request.transport = value.trim().to_owned(),
                "content-length" => body = value.trim().parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    None
}

fn base64(data: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { SET[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

fn sdp(hub: &VideoHub) -> Option<String> {
    let end = Instant::now() + FIRST_UNIT;
    let (sps, pps) = loop {
        if let Some(p) = hub.params() {
            break p;
        }
        if Instant::now() >= end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let level: String = sps.iter().skip(1).take(3).map(|b| format!("{b:02x}")).collect();
    Some(format!(
        "v=0\r\no=- 0 0 IN IP4 0.0.0.0\r\ns=Freestar\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\nm=video 0 RTP/AVP {PAYLOAD_TYPE}\r\n\
         a=rtpmap:{PAYLOAD_TYPE} H264/90000\r\na=fmtp:{PAYLOAD_TYPE} packetization-mode=1;profile-level-id={level};sprop-parameter-sets={},{}\r\n\
         a=control:trackID=0\r\n",
        base64(&sps),
        base64(&pps)
    ))
}

fn reply(out: &Mutex<TcpStream>, status: &str, cseq: &str, extra: &str, body: &str) -> bool {
    let length = if body.is_empty() { String::new() } else { format!("Content-Length: {}\r\n", body.len()) };
    let text = format!("RTSP/1.0 {status}\r\nCSeq: {cseq}\r\n{extra}{length}\r\n{body}");
    out.lock().unwrap().write_all(text.as_bytes()).is_ok()
}

/// Sends the hub's units to one client until it stops taking them or the stream ends, then closes the connection.
fn play(hub: &VideoHub, out: Arc<Mutex<TcpStream>>) -> bool {
    let units = hub.subscribe();
    std::thread::Builder::new()
        .name("rtsp-play".into())
        .spawn(move || {
            let mut seq = 0u16;
            for unit in units {
                let mut bytes = Vec::with_capacity(unit.data.len() + 256);
                for packet in packetize(&unit, &mut seq, 0x5ee5_7a50) {
                    bytes.extend([b'$', 0]);
                    bytes.extend((packet.len() as u16).to_be_bytes());
                    bytes.extend(packet);
                }
                if out.lock().unwrap().write_all(&bytes).is_err() {
                    break;
                }
            }
            let _ = out.lock().unwrap().shutdown(Shutdown::Both);
        })
        .is_ok()
}

fn client(conn: TcpStream, hub: &VideoHub) {
    let _ = conn.set_nonblocking(false);
    let _ = conn.set_read_timeout(Some(IDLE));
    let _ = conn.set_write_timeout(Some(IDLE));
    let (Ok(read), Ok(control)) = (conn.try_clone(), conn.try_clone()) else { return };
    let out = Arc::new(Mutex::new(conn));
    let mut r = BufReader::new(read);
    let (mut set_up, mut playing) = (false, false);
    while let Some(q) = request(&mut r) {
        let ours = q.path == "/stream" || q.path == "/stream/trackID=0";
        let sent = match q.method.as_str() {
            "OPTIONS" => reply(&out, "200 OK", &q.cseq, "Public: OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN, GET_PARAMETER\r\n", ""),
            "GET_PARAMETER" => reply(&out, "200 OK", &q.cseq, "", ""),
            _ if !ours => reply(&out, "404 Not Found", &q.cseq, "", ""),
            "DESCRIBE" => match sdp(hub) {
                Some(body) => reply(&out, "200 OK", &q.cseq, "Content-Type: application/sdp\r\n", &body),
                None => reply(&out, "503 Service Unavailable", &q.cseq, "", ""),
            },
            "SETUP" if !q.transport.contains("RTP/AVP/TCP") => reply(&out, "461 Unsupported Transport", &q.cseq, "", ""),
            "SETUP" => {
                set_up = true;
                let extra = format!("Transport: RTP/AVP/TCP;unicast;interleaved=0-1\r\nSession: {SESSION}\r\n");
                reply(&out, "200 OK", &q.cseq, &extra, "")
            }
            // with no stream the play thread would wait for one, and outlive a client that leaves
            "PLAY" if !set_up || hub.params().is_none() => reply(&out, "455 Method Not Valid in This State", &q.cseq, "", ""),
            "PLAY" => {
                let sent = reply(&out, "200 OK", &q.cseq, &format!("Session: {SESSION}\r\n"), "");
                if sent && !playing {
                    playing = play(hub, out.clone());
                    // a player sends nothing for as long as it likes; a gone one is found by the writes
                    let _ = control.set_read_timeout(None);
                }
                sent && playing
            }
            "TEARDOWN" => {
                reply(&out, "200 OK", &q.cseq, &format!("Session: {SESSION}\r\n"), "");
                false
            }
            _ => reply(&out, "501 Not Implemented", &q.cseq, "", ""),
        };
        if !sent {
            break;
        }
    }
    let _ = control.shutdown(Shutdown::Both);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::video::AccessUnit;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn key(n: u64) -> AccessUnit {
        AccessUnit { data: vec![0, 0, 0, 1, 0x67, 0x64, 0x00, 0x2a, 9, 0, 0, 0, 1, 0x68, 0xee, 0x3c, 0, 0, 1, 0x65, 1, 2, 3], key: true, pts_ms: n }
    }

    struct Server {
        hub: Arc<VideoHub>,
        stop: Arc<AtomicBool>,
        addr: std::net::SocketAddr,
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
        }
    }

    fn server() -> Server {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let (hub, stop) = (Arc::new(VideoHub::default()), Arc::new(AtomicBool::new(false)));
        let addr = l.local_addr().unwrap();
        let (h, s) = (hub.clone(), stop.clone());
        std::thread::spawn(move || serve(&l, h, s));
        Server { hub, stop, addr }
    }

    fn connect(s: &Server) -> TcpStream {
        let c = TcpStream::connect(s.addr).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        c
    }

    /// Sends one request and reads the reply's head and body.
    fn ask(c: &mut TcpStream, method: &str, path: &str, extra: &str) -> (u16, String, String) {
        write!(c, "{method} rtsp://unit:4554{path} RTSP/1.0\r\nCSeq: 5\r\n{extra}\r\n").unwrap();
        let mut head = Vec::new();
        let mut b = [0u8];
        while !head.ends_with(b"\r\n\r\n") {
            c.read_exact(&mut b).unwrap();
            head.push(b[0]);
        }
        let head = String::from_utf8(head).unwrap();
        let len = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).map_or(0, |v| v.parse().unwrap());
        let mut body = vec![0; len];
        c.read_exact(&mut body).unwrap();
        (head.split(' ').nth(1).unwrap().parse().unwrap(), head, String::from_utf8(body).unwrap())
    }

    const TCP: &str = "Transport: RTP/AVP/TCP;unicast;interleaved=0-1\r\n";

    #[test]
    fn a_request_with_a_body_is_answered_and_the_next_one_still_is() {
        let s = server();
        let mut c = connect(&s);
        let (code, _, _) = ask(&mut c, "GET_PARAMETER", "/stream", "Content-Type: text/parameters\r\nContent-Length: 11\r\n\r\nkeepalive");
        assert_eq!(code, 200);
        let (code, _, _) = ask(&mut c, "OPTIONS", "/stream", "");
        assert_eq!(code, 200, "the body was read as a request and ended the connection");
    }

    #[test]
    fn describe_returns_sdp_with_the_parameter_sets() {
        let s = server();
        s.hub.publish(key(0));
        let mut c = connect(&s);
        let (code, head, _) = ask(&mut c, "OPTIONS", "/stream", "");
        assert!(code == 200 && head.contains("DESCRIBE") && head.contains("CSeq: 5"), "{head}");
        let (code, head, sdp) = ask(&mut c, "DESCRIBE", "/stream", "Accept: application/sdp\r\n");
        assert!(code == 200 && head.contains("Content-Type: application/sdp"), "{head}");
        assert!(sdp.contains("a=rtpmap:96 H264/90000") && sdp.contains("profile-level-id=64002a"), "{sdp}");
        assert!(sdp.contains("sprop-parameter-sets=Z2QAKgk=,aO48"), "{sdp}");
    }

    #[test]
    fn describe_waits_for_the_first_frame_of_a_restarted_stream_in_a_very_dark_scene() {
        // after a zoom the stream is made anew, and the first key unit comes a whole exposure later: up to 1 s a frame at the
        // darkest, and on the unit the answer took 1.9 s at 1 s exposures
        let s = server();
        let hub = s.hub.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2500));
            hub.publish(key(0));
        });
        let (code, _, sdp) = ask(&mut connect(&s), "DESCRIBE", "/stream", "");
        assert_eq!(code, 200, "a client that is told 503 gives up on the stream");
        assert!(sdp.contains("sprop-parameter-sets"), "{sdp}");
    }

    #[test]
    fn describe_before_any_frame_is_503() {
        let s = server();
        assert_eq!(ask(&mut connect(&s), "DESCRIBE", "/stream", "").0, 503);
    }

    #[test]
    fn play_sends_interleaved_rtp_from_a_key_unit_and_teardown_ends_it() {
        let s = server();
        s.hub.publish(key(0));
        let mut c = connect(&s);
        let (code, head, _) = ask(&mut c, "SETUP", "/stream/trackID=0", TCP);
        assert!(code == 200 && head.contains("interleaved=0-1") && head.contains("Session: "), "{head}");
        assert_eq!(ask(&mut c, "PLAY", "/stream", "").0, 200);
        std::thread::sleep(Duration::from_millis(200));
        s.hub.publish(key(100));
        let mut head = [0u8; 4];
        c.read_exact(&mut head).unwrap();
        assert_eq!((head[0], head[1]), (b'$', 0));
        let mut packet = vec![0; usize::from(u16::from_be_bytes([head[2], head[3]]))];
        c.read_exact(&mut packet).unwrap();
        assert_eq!((packet[0], packet[1] & 0x7f, packet[12] & 0x1f), (0x80, 96, 7), "the first packet is the SPS");
        // an RTCP frame from the client is skipped, and the next request is still read
        c.write_all(&[b'$', 1, 0, 2, 9, 9]).unwrap();
        write!(c, "TEARDOWN rtsp://unit:4554/stream RTSP/1.0\r\nCSeq: 9\r\n\r\n").unwrap();
        let mut rest = Vec::new();
        let _ = c.read_to_end(&mut rest);
        assert!(String::from_utf8_lossy(&rest).contains("RTSP/1.0 200"), "answered, then closed");
    }

    #[test]
    fn udp_transport_and_other_paths_are_refused() {
        let s = server();
        s.hub.publish(key(0));
        let mut c = connect(&s);
        assert_eq!(ask(&mut c, "SETUP", "/stream/trackID=0", "Transport: RTP/AVP;unicast;client_port=5000-5001\r\n").0, 461);
        assert_eq!(ask(&mut c, "DESCRIBE", "/other", "").0, 404);
        assert_eq!(ask(&mut c, "PLAY", "/stream", "").0, 455, "nothing was set up");
        assert_eq!(ask(&mut c, "RECORD", "/stream", "").0, 501);
    }

    #[test]
    fn play_with_no_stream_running_is_refused_so_nothing_waits_on_one() {
        let s = server();
        let mut c = connect(&s);
        ask(&mut c, "SETUP", "/stream/trackID=0", TCP);
        assert_eq!(ask(&mut c, "PLAY", "/stream", "").0, 455);
    }

    #[test]
    fn an_oversized_request_closes_the_connection() {
        let s = server();
        let mut c = connect(&s);
        let _ = c.write_all(&vec![b'a'; 20_000]);
        let mut out = Vec::new();
        let _ = c.read_to_end(&mut out);
        assert!(out.is_empty());
        s.hub.publish(key(0));
        assert_eq!(ask(&mut connect(&s), "OPTIONS", "/stream", "").0, 200, "the server is unharmed");
    }

    #[test]
    fn a_third_client_is_refused() {
        let s = server();
        let (mut a, mut b) = (connect(&s), connect(&s));
        assert_eq!(ask(&mut a, "OPTIONS", "/stream", "").0, 200);
        assert_eq!(ask(&mut b, "OPTIONS", "/stream", "").0, 200);
        let mut c = connect(&s);
        let mut out = Vec::new();
        let _ = c.read_to_end(&mut out);
        assert!(out.is_empty(), "closed at once");
    }

    #[test]
    fn the_end_of_the_stream_closes_a_playing_client() {
        let s = server();
        s.hub.publish(key(0));
        let mut c = connect(&s);
        ask(&mut c, "SETUP", "/stream/trackID=0", TCP);
        ask(&mut c, "PLAY", "/stream", "");
        std::thread::sleep(Duration::from_millis(200));
        s.hub.clear();
        let mut out = Vec::new();
        assert!(c.read_to_end(&mut out).is_ok(), "closed, not timed out");
    }
}
