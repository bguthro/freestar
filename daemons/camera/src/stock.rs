//! One request to the stock imager on its 4700 socket. Events share that connection, so the reply is the line with our id.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

const ID: u64 = 9_000_002;

/// The result of a code 0 reply, or `None` when the reply is another code, does not come within `wait` in all (a stock that streams events
/// and never answers is given up on then, review R16), or the connection fails.
pub fn call(addr: SocketAddr, method: &str, params: Value, wait: Duration) -> Option<Value> {
    let end = Instant::now() + wait;
    let mut s = TcpStream::connect_timeout(&addr, wait).ok()?;
    s.set_write_timeout(Some(wait)).ok()?;
    write!(s, "{}\r\n", json!({"id": ID, "method": method, "params": params})).ok()?;
    let mut r = BufReader::new(s.try_clone().ok()?.take(1 << 20));
    let mut line = String::new();
    // at most 1000 lines, as before
    for _ in 0..1000 {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        s.set_read_timeout(Some(left)).ok()?;
        line.clear();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
        if v["id"] == ID {
            return (v["code"] == 0).then(|| v["result"].clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_stock_that_streams_events_and_never_answers_is_given_up_on_at_the_deadline() {
        // review R16: each read had its own 5 s, and up to 1000 lines were read, so a stream of events kept the call (and viewd's one thread) going
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(5) {
                if c.write_all(b"{\"Event\":\"PiStatus\"}\r\n").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let t = Instant::now();
        assert_eq!(call(addr, "get_setting", json!({}), Duration::from_millis(700)), None);
        assert!(t.elapsed() < Duration::from_secs(2), "the call ran {:?}", t.elapsed());
        let _ = server.join();
    }

    #[test]
    fn the_reply_with_our_id_is_found_among_events_and_a_nonzero_code_is_none() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for code in [0, 207] {
                let (mut c, _) = l.accept().unwrap();
                let mut line = String::new();
                BufReader::new(c.try_clone().unwrap()).read_line(&mut line).unwrap();
                write!(c, "{{\"Event\":\"x\"}}\r\nnot json\r\n{{\"id\":9000002,\"code\":{code},\"result\":{{\"a\":1}}}}\r\n").unwrap();
            }
        });
        assert_eq!(call(addr, "m", json!({}), Duration::from_secs(2)), Some(json!({"a": 1})));
        assert_eq!(call(addr, "m", json!({}), Duration::from_secs(2)), None);
        server.join().unwrap();
    }
}
