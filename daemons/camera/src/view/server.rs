//! The 4800 socket: JSON request lines in, framed replies and image messages out. Request and reply bodies are never logged.

use super::hub::Hub;
use super::wire::{image, parse_request, reply, stacked, Code};
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The longest request line accepted; a longer one closes the connection.
const MAX_LINE: usize = 64 * 1024;
/// The most connections kept: each may hold a picture while it is sent. A newer one closes the oldest, so a client that
/// vanished cannot keep the app out.
const MAX_CLIENTS: usize = 4;

fn send(out: &Mutex<TcpStream>, bytes: &[u8]) -> bool {
    out.lock().map(|mut s| s.write_all(bytes).is_ok()).unwrap_or(false)
}

/// Reads a line of at most `MAX_LINE` bytes; `None` at the end of the stream, an error, or an over-long line.
fn read_line(r: &mut impl BufRead) -> Option<String> {
    let mut buf = Vec::new();
    loop {
        let (done, used) = {
            let chunk = r.fill_buf().ok()?;
            if chunk.is_empty() {
                return None;
            }
            match chunk.iter().position(|b| *b == b'\n') {
                Some(i) => {
                    buf.extend_from_slice(&chunk[..=i]);
                    (true, i + 1)
                }
                None => {
                    buf.extend_from_slice(chunk);
                    (false, chunk.len())
                }
            }
        };
        r.consume(used);
        if buf.len() > MAX_LINE {
            return None;
        }
        if done {
            return String::from_utf8(buf).ok();
        }
    }
}

/// Sends the stacking daemon's picture (width and height as LE u16, then the RGB words); `None` when there is none.
fn send_stacked(out: &Mutex<TcpStream>, id: u8, file: &Path) -> Option<bool> {
    let b = std::fs::read(file).ok()?;
    let (size, raw) = b.split_at_checked(4)?;
    let (width, height) = (u16::from_le_bytes([size[0], size[1]]), u16::from_le_bytes([size[2], size[3]]));
    if raw.len() != usize::from(width) * usize::from(height) * 6 || raw.is_empty() {
        return None;
    }
    let (head, tail) = stacked(id, width, height, raw);
    // one lock for the three parts, so a preview frame cannot land between them
    Some(out.lock().map(|mut s| [&head[..], raw, &tail[..]].iter().all(|part| s.write_all(part).is_ok())).unwrap_or(false))
}

fn connection(stream: TcpStream, hub: Arc<Hub>, stop: Arc<AtomicBool>, picture: Arc<PathBuf>) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let Ok(read_half) = stream.try_clone() else { return };
    let out = Arc::new(Mutex::new(stream));
    let mut reader = BufReader::new(read_half);
    // the flag of the stream this connection is sending, one per stream: a stop then a begin must not wake the old sender again (review R22)
    let mut streaming: Option<Arc<AtomicBool>> = None;
    while !stop.load(Ordering::SeqCst) {
        let Some(line) = read_line(&mut reader) else { break };
        let req = match parse_request(&line) {
            Some(Ok(req)) => req,
            refused => {
                let why = refused.and_then(Result::err).unwrap_or("unknown mothod");
                if !send(&out, &reply(Code::Error, 0, why)) {
                    break;
                }
                continue;
            }
        };
        let ok = match req.method.as_str() {
            "test_connection" => send(&out, &reply(Code::Ok, req.id, "server connected!")),
            "begin_streaming" => {
                if streaming.is_none() {
                    let flag = Arc::new(AtomicBool::new(true));
                    streaming = Some(flag.clone());
                    let rx = hub.subscribe();
                    let (out2, id, stop2) = (out.clone(), req.id, stop.clone());
                    std::thread::spawn(move || {
                        while flag.load(Ordering::SeqCst) && !stop2.load(Ordering::SeqCst) {
                            match rx.recv_timeout(Duration::from_millis(200)) {
                                Ok(f) => {
                                    if !flag.load(Ordering::SeqCst) {
                                        break; // stopped while the frame was on its way
                                    }
                                    if !send(&out2, &image(id, f.width, f.height, &f.words)) {
                                        break;
                                    }
                                }
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                                Err(_) => break,
                            }
                        }
                    });
                }
                send(&out, &reply(Code::Ok, req.id, "done"))
            }
            "stop_streaming" => {
                if let Some(flag) = streaming.take() {
                    flag.store(false, Ordering::SeqCst);
                }
                send(&out, &reply(Code::Ok, req.id, "done"))
            }
            // with nothing to send stock answers an error text (data type 1), and the app tells an error from a picture by that
            "get_stacked_img" => send_stacked(&out, req.id, &picture).unwrap_or_else(|| send(&out, &reply(Code::Error, req.id, "there is no image now"))),
            // the app asks for the current preview frame when a view opens: the frame last sent to the stream, under this request's id
            "get_current_img" => match hub.latest() {
                Some(f) => send(&out, &image(req.id, f.width, f.height, &f.words)),
                None => send(&out, &reply(Code::Error, req.id, "there is no image now")),
            },
            _ => send(&out, &reply(Code::Error, req.id, "unknown mothod")),
        };
        if !ok {
            break;
        }
    }
    if let Some(flag) = streaming {
        flag.store(false, Ordering::SeqCst);
    }
    // closed here, not left to the server's copy of the socket, which would hold it open until that is dropped
    let _ = out.lock().map(|s| s.shutdown(Shutdown::Both));
}

/// Serves connections on `listener` until `stop` is set; each connection has its own thread.
pub fn serve(listener: &TcpListener, hub: Arc<Hub>, stop: Arc<AtomicBool>, picture: PathBuf) {
    let picture = Arc::new(picture);
    let _ = listener.set_nonblocking(true);
    let mut open: Vec<(TcpStream, Arc<AtomicBool>)> = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((s, _)) => {
                let _ = s.set_nonblocking(false);
                // only connections still being served count toward the limit (review R14: closed ones stayed in the list and got the live
                // stream evicted)
                open.retain(|(_, alive)| alive.load(Ordering::SeqCst));
                let alive = Arc::new(AtomicBool::new(true));
                if let Ok(handle) = s.try_clone() {
                    open.push((handle, alive.clone()));
                }
                if open.len() > MAX_CLIENTS {
                    let _ = open.remove(0).0.shutdown(Shutdown::Both);
                }
                let (h, st, p) = (hub.clone(), stop.clone(), picture.clone());
                std::thread::spawn(move || {
                    connection(s, h, st, p);
                    alive.store(false, Ordering::SeqCst);
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}
