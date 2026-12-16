//! The 4800 socket: JSON request lines in, framed replies and image messages out. Request and reply bodies are never logged.

use super::hub::Hub;
use super::wire::{image, parse_request, reply, stacked, Code};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The longest request line accepted; a longer one closes the connection.
const MAX_LINE: usize = 64 * 1024;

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

/// The stacking daemon's picture (width and height as LE u16, then the RGB words) as a message; `None` when there is none.
fn stacked_message(id: u8, file: &Path) -> Option<Vec<u8>> {
    let b = std::fs::read(file).ok()?;
    let (size, raw) = b.split_at_checked(4)?;
    let (width, height) = (u16::from_le_bytes([size[0], size[1]]), u16::from_le_bytes([size[2], size[3]]));
    (raw.len() == usize::from(width) * usize::from(height) * 6 && !raw.is_empty()).then(|| stacked(id, width, height, raw))
}

fn connection(stream: TcpStream, hub: Arc<Hub>, stop: Arc<AtomicBool>, picture: Arc<PathBuf>) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let Ok(read_half) = stream.try_clone() else { return };
    let out = Arc::new(Mutex::new(stream));
    let mut reader = BufReader::new(read_half);
    let streaming = Arc::new(AtomicBool::new(false));
    while !stop.load(Ordering::SeqCst) {
        let Some(line) = read_line(&mut reader) else { break };
        let Some(req) = parse_request(&line) else {
            if !send(&out, &reply(Code::Error, 0, "unknown mothod")) {
                break;
            }
            continue;
        };
        let ok = match req.method.as_str() {
            "test_connection" => send(&out, &reply(Code::Ok, req.id, "server connected!")),
            "begin_streaming" => {
                let first = !streaming.swap(true, Ordering::SeqCst);
                if first {
                    let rx = hub.subscribe();
                    let (out2, flag, id, stop2) = (out.clone(), streaming.clone(), req.id, stop.clone());
                    std::thread::spawn(move || {
                        while flag.load(Ordering::SeqCst) && !stop2.load(Ordering::SeqCst) {
                            match rx.recv_timeout(Duration::from_millis(200)) {
                                Ok(f) => {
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
                streaming.store(false, Ordering::SeqCst);
                send(&out, &reply(Code::Ok, req.id, "done"))
            }
            "get_stacked_img" => match stacked_message(req.id, &picture) {
                Some(m) => send(&out, &m),
                None => send(&out, &reply(Code::Ok, req.id, "there is no image now")),
            },
            _ => send(&out, &reply(Code::Error, req.id, "unknown mothod")),
        };
        if !ok {
            break;
        }
    }
    streaming.store(false, Ordering::SeqCst);
}

/// Serves connections on `listener` until `stop` is set; each connection has its own thread.
pub fn serve(listener: &TcpListener, hub: Arc<Hub>, stop: Arc<AtomicBool>, picture: PathBuf) {
    let picture = Arc::new(picture);
    let _ = listener.set_nonblocking(true);
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((s, _)) => {
                let _ = s.set_nonblocking(false);
                let (h, st, p) = (hub.clone(), stop.clone(), picture.clone());
                std::thread::spawn(move || connection(s, h, st, p));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}
