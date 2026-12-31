//! The camera service: one process serves capture requests on a Unix socket, one client at a time, in turn.
//!
//! A request is one JSON line: `{"cmd":"ping"}` or `{"cmd":"capture","exposure_us":N,"gain":N|"stock_gain":N,"count":N}`.
//! `{"cmd":"stream","exposure_us":N,"gain":N|"stock_gain":N}` streams: a header line, then frames back to back until the client
//! closes the connection (see `stream`). The reply to a capture is one JSON line, then for a capture `bytes` of frame data: `count` frames, each 1920 x 1080 little-endian
//! 16-bit words in the sensor's orientation (RGGB, 12-bit data as the sensor gives it). The camera is opened for a capture
//! and released after it, so a client that stops the daemon, or a stock start after it, finds the sensor free.

use crate::capture::{capture, set_controls_retrying};
use crate::device::Device;
use crate::error::CaptureError;
use crate::frame::{SENSOR_HEIGHT, SENSOR_WIDTH};
use crate::metrics::CameraMetrics;
use crate::sensor::{black_offset_for_gain, check_gain, exposure_lines, sensor_gain_for_stock, BLACK_OK_MAX_GAIN, SLAVE_LINES};
use crate::frame::le_bytes;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use freestar_telemetry::Tracer;
use std::sync::Arc;
use std::time::Duration;

/// The most frames one request takes (8 frames are about 33 MB; a client asks again for more).
pub const MAX_FRAMES: u32 = 8;
/// The longest request line read.
const MAX_REQUEST: u64 = 4096;

#[derive(Debug, PartialEq)]
pub enum Request {
    Ping,
    Capture { exposure_us: u64, gain: u32, count: u32 },
    /// `shm`: the client can read frames from shared memory (see `shm`) and asks for them there.
    Stream { exposure_us: u64, gain: u32, shm: bool },
}

fn number(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(Value::as_u64)
}

fn gain_of(v: &Value) -> Result<u32, CaptureError> {
    match (v.get("gain"), v.get("stock_gain")) {
        (Some(_), Some(_)) => Err(CaptureError::BadRequest),
        (Some(g), None) => g.as_u64().and_then(|g| u32::try_from(g).ok()).ok_or(CaptureError::BadGain),
        (None, Some(s)) => sensor_gain_for_stock(s.as_u64().and_then(|s| u32::try_from(s).ok()).ok_or(CaptureError::BadGain)?),
        (None, None) => Err(CaptureError::BadGain),
    }
}

pub fn parse_request(line: &str) -> Result<Request, CaptureError> {
    let v: Value = serde_json::from_str(line).map_err(|_| CaptureError::BadRequest)?;
    match v.get("cmd").and_then(Value::as_str) {
        Some("ping") => Ok(Request::Ping),
        Some("stream") => {
            let exposure_us = number(&v, "exposure_us").ok_or(CaptureError::BadExposure)?;
            let gain = gain_of(&v)?;
            exposure_lines(exposure_us)?;
            check_gain(gain)?;
            Ok(Request::Stream { exposure_us, gain, shm: v.get("shm").and_then(Value::as_bool).unwrap_or(false) })
        }
        Some("capture") => {
            let exposure_us = number(&v, "exposure_us").ok_or(CaptureError::BadExposure)?;
            let gain = gain_of(&v)?;
            let count = match v.get("count") {
                None => 1,
                Some(c) => c.as_u64().and_then(|c| u32::try_from(c).ok()).ok_or(CaptureError::BadCount)?,
            };
            if count == 0 || count > MAX_FRAMES {
                return Err(CaptureError::BadCount);
            }
            Ok(Request::Capture { exposure_us, gain, count })
        }
        _ => Err(CaptureError::BadRequest),
    }
}

/// A reply: its header line and the frame bytes that follow.
pub struct Reply {
    pub header: Value,
    pub payload: Vec<u8>,
}

fn failure(e: CaptureError) -> Reply {
    Reply { header: json!({"ok": false, "reason": e.reason()}), payload: Vec::new() }
}

/// Answers one request line. `open` makes the device for a capture; the device is dropped (released) before this returns.
pub fn handle<D: Device>(open: &mut dyn FnMut() -> Result<D, CaptureError>, line: &str) -> Reply {
    let req = match parse_request(line) {
        Ok(r) => r,
        Err(e) => return failure(e),
    };
    match req {
        Request::Stream { .. } => failure(CaptureError::BadRequest),
        Request::Ping => Reply { header: json!({"ok": true, "service": "freestar-camerad"}), payload: Vec::new() },
        Request::Capture { exposure_us, gain, count } => {
            let frames = {
                let mut dev = match open() {
                    Ok(d) => d,
                    Err(e) => return failure(e),
                };
                match capture(&mut dev, exposure_us, gain, count) {
                    Ok(f) => f,
                    Err(e) => return failure(e),
                }
            };
            let mut payload = Vec::with_capacity(frames.len() * (SENSOR_WIDTH * SENSOR_HEIGHT * 2) as usize);
            for f in &frames {
                for w in f.data.iter() {
                    payload.extend_from_slice(&w.to_le_bytes());
                }
            }
            Reply {
                header: json!({"ok": true, "width": SENSOR_WIDTH, "height": SENSOR_HEIGHT, "count": frames.len(),
                               "exposure_us": exposure_us, "gain": gain, "bytes": payload.len(),
                               "black_ok": gain <= BLACK_OK_MAX_GAIN}),
                payload,
            }
        }
    }
}

/// Streams frames to `out` until it fails or `stop()`: a header line, then each frame as 16-bit little-endian words. The first
/// frame the device gives is dropped. A failure before the header is a named reply; one after it closes the connection.
fn run_stream<D: Device>(
    open: &mut dyn FnMut() -> Result<D, CaptureError>,
    out: &mut UnixStream,
    exposure_us: u64,
    gain: u32,
    shm: bool,
    stop: &dyn Fn() -> bool,
    metrics: Option<&CameraMetrics>,
) -> u64 {
    let mut frames_out = 0u64;
    let begin = |dev: &mut D| -> Result<(), CaptureError> {
        dev.set_black_offset(black_offset_for_gain(gain));
        let lines = exposure_lines(exposure_us)?;
        set_controls_retrying(dev, lines, gain)?;
        dev.start()?;
        dev.next_frame().map(|_| ())
    };
    let mut dev = match open() {
        Ok(d) => d,
        Err(e) => {
            reply_failure(out, e);
            return 0;
        }
    };
    // an exposure in flight is given up when the client leaves, so the next client is not kept waiting for it
    if let Ok(watch) = out.try_clone() {
        dev.set_abort(Box::new(move || peer_gone(&watch)));
    }
    if let Err(e) = begin(&mut dev) {
        dev.stop();
        reply_failure(out, e);
        return 0;
    }
    let size = (SENSOR_WIDTH * SENSOR_HEIGHT * 2) as usize;
    // the exposure in force, in lines (`begin` has checked it)
    let mut lines = exposure_lines(exposure_us).unwrap_or(0);
    // a client that can read shared memory gets its frames there, if the place for them can be made
    let mut ring = if shm { crate::shm::Ring::create(&crate::shm::dir()).ok() } else { None };
    let mut head = json!({"ok": true, "width": SENSOR_WIDTH, "height": SENSOR_HEIGHT, "frame_bytes": size, "exposure_us": exposure_us,
                      "gain": gain, "black_ok": gain <= BLACK_OK_MAX_GAIN});
    if let Some(r) = &ring {
        head["shm"] = json!({"path": r.path().to_string_lossy(), "slots": crate::shm::SLOTS});
    }
    let _ = out.set_write_timeout(Some(Duration::from_secs(10)));
    if writeln!(out, "{head}").is_ok() {
        if let Some(ring) = ring.as_mut() {
            frames_out = stream_shared(&mut dev, out, ring, stop, metrics, lines);
        } else {
            // Frames are sent on a thread of their own, so that copying the next one out of the driver overlaps sending the last.
            let Ok(mut writer) = out.try_clone() else {
                dev.stop();
                return 0;
            };
            let (to_sender, from_getter) = std::sync::mpsc::sync_channel::<crate::frame::RawFrame>(1);
            frames_out = std::thread::scope(|scope| {
                let sender = scope.spawn(move || {
                    let (mut sent, mut took, mut counted) = (0u64, 0.0f64, 0u32);
                    for frame in from_getter {
                        let began = std::time::Instant::now();
                        if write_all_through_blinks(&mut writer, &le_bytes(&frame.data), CLIENT_STALL).is_err() {
                            break;
                        }
                        sent += 1;
                        took += began.elapsed().as_secs_f64() * 1e3;
                        counted += 1;
                        if counted == 100 {
                            eprintln!("freestar-camerad: a frame takes {:.1} ms to send", took / 100.0);
                            (took, counted) = (0.0, 0);
                        }
                    }
                    sent
                });
                let mut pending = Vec::new();
                let mut period = Duration::ZERO;
                let mut due = std::time::Instant::now();
                while !stop() {
                    apply_settings(&mut dev, out, &mut pending, &mut period, &mut Vec::new(), &mut lines);
                    // a client that wants fewer frames than the sensor gives: the others are not worth unpacking
                    if std::time::Instant::now() < due {
                        if dev.skip_frame().is_err() {
                            break;
                        }
                        continue;
                    }
                    due = std::time::Instant::now() + period;
                    let began = std::time::Instant::now();
                    let Ok(frame) = dev.next_frame() else {
                        if let Some(m) = metrics {
                            m.failed();
                        }
                        break;
                    };
                    if frame.width != SENSOR_WIDTH || frame.height != SENSOR_HEIGHT || frame.data.len() * 2 != size {
                        if let Some(m) = metrics {
                            m.failed();
                        }
                        break;
                    }
                    if let Some(m) = metrics {
                        m.frame(began.elapsed());
                    }
                    // a sender that has stopped (the client left, stopped reading, or the socket failed) ends the stream; a full channel is
                    // waited on in short steps so that a stop is still noticed
                    let mut waiting = frame;
                    let gone = loop {
                        match to_sender.try_send(waiting) {
                            Ok(()) => break false,
                            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => break true,
                            Err(std::sync::mpsc::TrySendError::Full(back)) => {
                                if stop() {
                                    break true;
                                }
                                waiting = back;
                                std::thread::sleep(Duration::from_millis(2));
                            }
                        }
                    };
                    if gone {
                        break;
                    }
                }
                drop(to_sender);
                sender.join().unwrap_or(0)
            });
        }
    }
    dev.stop();
    frames_out
}

/// The shared-memory stream: each frame is unpacked into a free place of the ring and the client is told which (`{"slot":N}`). The client
/// gives a place back with `{"cmd":"release","slot":N}` when it is done with the frame; while it holds every place the frames are skipped.
fn stream_shared<D: Device>(dev: &mut D, out: &mut UnixStream, ring: &mut crate::shm::Ring, stop: &dyn Fn() -> bool, metrics: Option<&CameraMetrics>, mut lines: u32) -> u64 {
    let mut free: Vec<usize> = (0..crate::shm::SLOTS).rev().collect();
    let (mut pending, mut released, mut period) = (Vec::new(), Vec::new(), Duration::ZERO);
    let (mut due, mut sent, mut took, mut counted) = (std::time::Instant::now(), 0u64, 0.0f64, 0u32);
    while !stop() {
        apply_settings(dev, out, &mut pending, &mut period, &mut released, &mut lines);
        for slot in released.drain(..) {
            if slot < crate::shm::SLOTS && !free.contains(&slot) {
                free.push(slot);
            }
        }
        // a client that wants fewer frames than the sensor gives, or holds every place: the others are not worth unpacking
        if std::time::Instant::now() < due || free.is_empty() {
            if dev.skip_frame().is_err() {
                break;
            }
            continue;
        }
        due = std::time::Instant::now() + period;
        let began = std::time::Instant::now();
        let slot = free[free.len() - 1];
        if dev.next_frame_into(ring.slot_mut(slot)).is_err() {
            if let Some(m) = metrics {
                m.failed();
            }
            break;
        }
        free.pop();
        if let Some(m) = metrics {
            m.frame(began.elapsed());
        }
        if writeln!(out, r#"{{"slot":{slot}}}"#).is_err() {
            break;
        }
        sent += 1;
        took += began.elapsed().as_secs_f64() * 1e3;
        counted += 1;
        if counted == 100 {
            eprintln!("freestar-camerad: a frame takes {:.1} ms to get (shared memory)", took / 100.0);
            (took, counted) = (0.0, 0);
        }
    }
    sent
}

/// `write_all` that waits out `WouldBlock`: while the stream's reader looks for settings it switches the shared socket to non-blocking
/// for a moment, and a write that lands in that moment is only told to try again. A client that takes nothing for `give_up_after`
/// (the socket's own write timeout looks the same, as `WouldBlock`) has stopped reading: the write fails, so the stream can end.
fn write_all_through_blinks(to: &mut UnixStream, mut bytes: &[u8], give_up_after: Duration) -> std::io::Result<()> {
    let mut last_progress = std::time::Instant::now();
    while !bytes.is_empty() {
        match to.write(bytes) {
            Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
            Ok(n) => {
                bytes = &bytes[n..];
                last_progress = std::time::Instant::now();
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {
                if last_progress.elapsed() > give_up_after {
                    return Err(std::io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(Duration::from_micros(200));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// How long a client may take nothing from the stream before the stream ends.
const CLIENT_STALL: Duration = Duration::from_secs(10);

/// Whether the client has closed its end. Data waiting (its settings) is not a hang-up, and on the unit (Linux) does not hide one.
#[cfg(target_os = "linux")]
fn peer_gone(s: &UnixStream) -> bool {
    use std::os::fd::AsRawFd;
    let mut pfd = libc::pollfd { fd: s.as_raw_fd(), events: libc::POLLRDHUP, revents: 0 };
    let n = unsafe { libc::poll(&mut pfd, 1, 0) };
    n > 0 && pfd.revents & (libc::POLLRDHUP | libc::POLLHUP | libc::POLLERR) != 0
}

/// Elsewhere (the host tests): a peek that finds the end of the stream.
#[cfg(not(target_os = "linux"))]
fn peer_gone(s: &UnixStream) -> bool {
    use std::os::fd::AsRawFd;
    let mut byte = 0u8;
    let n = unsafe { libc::recv(s.as_raw_fd(), (&mut byte as *mut u8).cast(), 1, libc::MSG_PEEK | libc::MSG_DONTWAIT) };
    n == 0
}

/// Takes the `set` and `release` lines the client has sent since the last frame and changes exposure and gain while streaming. Anything
/// else is ignored. Never blocks.
fn apply_settings<D: Device>(dev: &mut D, from: &mut UnixStream, pending: &mut Vec<u8>, period: &mut Duration, released: &mut Vec<usize>, lines: &mut u32) {
    if from.set_nonblocking(true).is_err() {
        return;
    }
    let mut chunk = [0u8; 256];
    while let Ok(n @ 1..) = from.read(&mut chunk) {
        pending.extend_from_slice(&chunk[..n]);
        if pending.len() > MAX_REQUEST as usize {
            break;
        }
    }
    let _ = from.set_nonblocking(false);
    while let Some(end) = pending.iter().position(|&b| b == b'\n') {
        let line: Vec<u8> = pending.drain(..=end).collect();
        let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };
        if v.get("cmd").and_then(Value::as_str) == Some("release") {
            released.extend(number(&v, "slot").and_then(|n| usize::try_from(n).ok()));
            continue;
        }
        if v.get("cmd").and_then(Value::as_str) != Some("set") {
            continue;
        }
        if let Some(period_us) = number(&v, "period_us") {
            *period = Duration::from_micros(period_us.min(1_000_000));
        }
        let (Some(exposure_us), Ok(gain)) = (number(&v, "exposure_us"), gain_of(&v)) else { continue };
        if let (Ok(wanted), Ok(gain)) = (exposure_lines(exposure_us), check_gain(gain)) {
            dev.set_black_offset(black_offset_for_gain(gain));
            // into the long exposures the driver restarts the sensor under the running stream, and from a short frame no frame then
            // comes (seen on the unit, D81): the stream is stopped and started around the change instead
            let restart = *lines < SLAVE_LINES && wanted >= SLAVE_LINES;
            if restart {
                dev.stop();
            }
            // a running stream is not held up by retries; one just stopped can be refused the write
            let written = if restart { set_controls_retrying(dev, wanted, gain) } else { dev.set_controls(wanted, gain) };
            if written.is_ok() {
                *lines = wanted;
            }
            if restart {
                // a start that fails ends the stream at the next frame
                let _ = dev.start();
            }
        }
    }
    // a line that never ends is not one of ours
    if pending.len() > MAX_REQUEST as usize {
        pending.clear();
    }
}

fn reply_failure(out: &mut UnixStream, e: CaptureError) {
    let _ = writeln!(out, "{}", failure(e).header);
}

fn serve_one<D: Device>(
    open: &mut dyn FnMut() -> Result<D, CaptureError>,
    mut stream: UnixStream,
    stop: &dyn Fn() -> bool,
    metrics: Option<&CameraMetrics>,
    tracer: Option<&Arc<Tracer>>,
) {
    // The accepted stream must block (the listener is non-blocking); a client that sends nothing gives up after 5 s.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut line = String::new();
    let read = match stream.try_clone() {
        Ok(s) => BufReader::new(s.take(MAX_REQUEST)).read_line(&mut line),
        Err(_) => return,
    };
    let reply = match read {
        Ok(n) if n > 0 && line.ends_with('\n') => {
            let parsed = parse_request(line.trim());
            if let Ok(Request::Stream { exposure_us, gain, shm }) = parsed {
                // one span for the whole stream (a span per frame would be thousands a minute): its settings and how many frames it gave
                let mut span = tracer.map(|t| t.root("stream"));
                let frames = run_stream(open, &mut stream, exposure_us, gain, shm, stop, metrics);
                if let Some(sp) = span.as_mut() {
                    sp.attr_int("exposure_us", exposure_us as i64);
                    sp.attr_int("gain", i64::from(gain));
                    sp.attr_int("frames", frames as i64);
                }
                return;
            }
            // a capture is a span; a ping or a bad line is not worth one
            let mut span = tracer.filter(|_| matches!(parsed, Ok(Request::Capture { .. }))).map(|t| t.root("capture"));
            // an exposure in flight is given up when the client leaves, so the next client is not kept waiting for it
            let watch = stream.try_clone().ok();
            let mut watched = || {
                let mut dev = open()?;
                if let Some(watch) = watch.as_ref().and_then(|w| w.try_clone().ok()) {
                    dev.set_abort(Box::new(move || peer_gone(&watch)));
                }
                Ok(dev)
            };
            // a client that must not wait in the queue behind a stream asks to be told that its turn has come
            if serde_json::from_str::<Value>(line.trim()).is_ok_and(|v| v["ack"] == true) {
                let _ = writeln!(stream, "{}", json!({"begun": true}));
            }
            let reply = handle(&mut watched, line.trim());
            if let (Some(sp), Ok(Request::Capture { exposure_us, gain, count })) = (span.as_mut(), &parsed) {
                sp.attr_int("exposure_us", *exposure_us as i64);
                sp.attr_int("gain", i64::from(*gain));
                sp.attr_int("count", i64::from(*count));
                if reply.header["ok"] != true {
                    sp.error("capture failed");
                }
            }
            reply
        }
        _ => failure(CaptureError::BadRequest),
    };
    let _ = writeln!(stream, "{}", reply.header);
    let _ = stream.write_all(&reply.payload);
}

/// Serves until `stop()` is true: one connection at a time, so two clients are answered in turn. Never logs a request.
pub fn serve<D: Device>(listener: &UnixListener, open: &mut dyn FnMut() -> Result<D, CaptureError>, stop: &dyn Fn() -> bool) {
    serve_inner(listener, open, stop, None, None);
}

/// `serve`, counting the stream's frames and failures in `metrics`.
pub fn serve_with_metrics<D: Device>(listener: &UnixListener, open: &mut dyn FnMut() -> Result<D, CaptureError>, stop: &dyn Fn() -> bool, metrics: &CameraMetrics) {
    serve_inner(listener, open, stop, Some(metrics), None);
}

/// `serve_with_metrics`, and a span for each capture and each stream sent to the collector `tracer` writes to.
pub fn serve_traced<D: Device>(
    listener: &UnixListener,
    open: &mut dyn FnMut() -> Result<D, CaptureError>,
    stop: &dyn Fn() -> bool,
    metrics: &CameraMetrics,
    tracer: Option<&Arc<Tracer>>,
) {
    serve_inner(listener, open, stop, Some(metrics), tracer);
}

fn serve_inner<D: Device>(
    listener: &UnixListener,
    open: &mut dyn FnMut() -> Result<D, CaptureError>,
    stop: &dyn Fn() -> bool,
    metrics: Option<&CameraMetrics>,
    tracer: Option<&Arc<Tracer>>,
) {
    let _ = listener.set_nonblocking(true);
    while !stop() {
        match listener.accept() {
            Ok((stream, _)) => serve_one(open, stream, stop, metrics, tracer),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::CONTROL_TRIES;
    use crate::frame::RawFrame;

    struct Fake {
        value: u16,
    }
    impl Device for Fake {
        fn set_controls(&mut self, _: u32, _: u32) -> Result<(), CaptureError> {
            Ok(())
        }
        fn start(&mut self) -> Result<(), CaptureError> {
            Ok(())
        }
        fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![self.value; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
        }
        fn stop(&mut self) {}
    }

    #[derive(Clone, Default)]
    struct Logged(std::sync::Arc<std::sync::Mutex<Vec<String>>>);
    impl Device for Logged {
        fn set_controls(&mut self, lines: u32, gain: u32) -> Result<(), CaptureError> {
            self.0.lock().unwrap().push(format!("controls {lines} {gain}"));
            Ok(())
        }
        fn start(&mut self) -> Result<(), CaptureError> {
            self.0.lock().unwrap().push("start".into());
            Ok(())
        }
        fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![0; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
        }
        fn skip_frame(&mut self) -> Result<(), CaptureError> {
            std::thread::sleep(Duration::from_millis(10));
            self.0.lock().unwrap().push("skip".into());
            Ok(())
        }
        fn stop(&mut self) {
            self.0.lock().unwrap().push("stop".into());
        }
    }

    #[test]
    fn with_a_period_the_frames_in_between_are_skipped_not_sent() {
        let (mut client, server) = UnixStream::pair().unwrap();
        let device = Logged::default();
        let log = device.0.clone();
        let service = std::thread::spawn(move || serve_one(&mut || Ok(device.clone()), server, &|| false, None, None));
        writeln!(client, r#"{{"cmd":"stream","exposure_us":10000,"gain":0}}"#).unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let mut head = String::new();
        reader.read_line(&mut head).unwrap();
        // settings come after the header: what arrives with the request itself is read with it and dropped
        writeln!(client, r#"{{"cmd":"set","period_us":100000}}"#).unwrap();
        let mut frame = vec![0u8; (SENSOR_WIDTH * SENSOR_HEIGHT * 2) as usize];
        reader.read_exact(&mut frame).unwrap();
        let t = std::time::Instant::now();
        (0..4).for_each(|_| reader.read_exact(&mut frame).unwrap());
        assert!(t.elapsed() >= Duration::from_millis(300), "{:?}", t.elapsed());
        assert!(log.lock().unwrap().iter().filter(|l| *l == "skip").count() >= 4);
        drop((reader, client));
        service.join().unwrap();
    }

    /// Streams at `from` microseconds, sets `to`, and returns what the device was told after the set.
    fn told_on_a_change(from: u64, to: u64) -> Vec<String> {
        let (mut client, server) = UnixStream::pair().unwrap();
        let device = Logged::default();
        let log = device.0.clone();
        let service = std::thread::spawn(move || serve_one(&mut || Ok(device.clone()), server, &|| false, None, None));
        writeln!(client, r#"{{"cmd":"stream","exposure_us":{from},"gain":0}}"#).unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let mut head = String::new();
        reader.read_line(&mut head).unwrap();
        writeln!(client, r#"{{"cmd":"set","exposure_us":{to},"gain":0}}"#).unwrap();
        let mut frame = vec![0u8; (SENSOR_WIDTH * SENSOR_HEIGHT * 2) as usize];
        let end = std::time::Instant::now() + Duration::from_secs(10);
        let wanted = format!("controls {} 0", exposure_lines(to).unwrap());
        while !log.lock().unwrap().contains(&wanted) {
            assert!(std::time::Instant::now() < end, "the set never arrived");
            reader.read_exact(&mut frame).unwrap();
        }
        reader.read_exact(&mut frame).unwrap();
        drop((reader, client));
        service.join().unwrap();
        let log = log.lock().unwrap().clone();
        let first = log.iter().position(|l| l == "start").unwrap() + 1;
        let last = log.len() - 1; // the stop that ends the stream
        log[first..last].iter().filter(|l| *l != "skip").cloned().collect()
    }

    #[test]
    fn a_set_into_long_exposures_restarts_the_stream_and_others_do_not() {
        // seen on the unit (D81): from 3 ms to 4 s on a running stream the driver's own restart delivered no frame
        let long = exposure_lines(4_000_000).unwrap();
        assert_eq!(told_on_a_change(3_000, 4_000_000), ["stop".to_string(), format!("controls {long} 0"), "start".to_string()]);
        for (from, to) in [(3_000, 3_000_000), (4_000_000, 8_000_000), (4_000_000, 3_000)] {
            assert_eq!(told_on_a_change(from, to), [format!("controls {} 0", exposure_lines(to).unwrap())], "{from} to {to}");
        }
    }

    #[test]
    fn a_set_line_changes_the_controls_without_restarting_and_a_bad_one_is_ignored() {
        let (mut client, server) = UnixStream::pair().unwrap();
        let device = Logged::default();
        let log = device.0.clone();
        let service = std::thread::spawn(move || serve_one(&mut || Ok(device.clone()), server, &|| false, None, None));
        writeln!(client, r#"{{"cmd":"stream","exposure_us":10000,"gain":0}}"#).unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let mut head = String::new();
        reader.read_line(&mut head).unwrap();
        let mut frame = vec![0u8; (SENSOR_WIDTH * SENSOR_HEIGHT * 2) as usize];
        reader.read_exact(&mut frame).unwrap();
        write!(client, "rubbish\n{{\"cmd\":\"set\",\"exposure_us\":0,\"gain\":1}}\n{{\"cmd\":\"set\",\"exposure_us\":20000,\"gain\":30}}\n").unwrap();
        let t = std::time::Instant::now();
        while log.lock().unwrap().len() < 3 {
            assert!(t.elapsed().as_secs() < 20, "the set line was never applied: {:?}", log.lock().unwrap());
            reader.read_exact(&mut frame).unwrap();
        }
        let (a, b) = (exposure_lines(10_000).unwrap(), exposure_lines(20_000).unwrap());
        assert_eq!(*log.lock().unwrap(), [format!("controls {a} 0"), "start".into(), format!("controls {b} 30")]);
        drop((reader, client));
        service.join().unwrap();
    }

    #[test]
    fn a_write_to_a_client_that_does_not_read_gives_up_and_one_that_does_read_gets_everything() {
        // nobody reads: the socket buffer fills and the write must end with an error, not wait for ever
        let (mut writer, reader) = UnixStream::pair().unwrap();
        writer.set_write_timeout(Some(Duration::from_millis(100))).unwrap();
        let big = vec![7u8; 8 * 1024 * 1024];
        let t = std::time::Instant::now();
        assert!(write_all_through_blinks(&mut writer, &big, Duration::from_millis(400)).is_err());
        assert!(t.elapsed() < Duration::from_secs(5), "gave up in {:?}", t.elapsed());
        drop(reader);
        // a reader that is slow but reading gets every byte
        let (mut writer, mut reader) = UnixStream::pair().unwrap();
        writer.set_write_timeout(Some(Duration::from_millis(100))).unwrap();
        let sink = std::thread::spawn(move || {
            let mut got = 0usize;
            let mut buf = vec![0u8; 64 * 1024];
            while got < 3 * 1024 * 1024 {
                std::thread::sleep(Duration::from_millis(2));
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => got += n,
                }
            }
            got
        });
        assert!(write_all_through_blinks(&mut writer, &vec![1u8; 3 * 1024 * 1024], Duration::from_secs(10)).is_ok());
        assert_eq!(sink.join().unwrap(), 3 * 1024 * 1024);
    }

    #[test]
    fn requests_parse() {
        assert_eq!(parse_request(r#"{"cmd":"ping"}"#), Ok(Request::Ping));
        assert_eq!(
            parse_request(r#"{"cmd":"capture","exposure_us":10000,"gain":5,"count":2}"#),
            Ok(Request::Capture { exposure_us: 10_000, gain: 5, count: 2 })
        );
        assert_eq!(
            parse_request(r#"{"cmd":"capture","exposure_us":10000,"stock_gain":80}"#),
            Ok(Request::Capture { exposure_us: 10_000, gain: 28, count: 1 })
        );
    }

    #[test]
    fn bad_requests_are_named() {
        for (line, want) in [
            ("nonsense", CaptureError::BadRequest),
            (r#"{"cmd":"reboot"}"#, CaptureError::BadRequest),
            (r#"{"cmd":"capture","gain":1}"#, CaptureError::BadExposure),
            (r#"{"cmd":"capture","exposure_us":1}"#, CaptureError::BadGain),
            (r#"{"cmd":"capture","exposure_us":1,"gain":1,"stock_gain":80}"#, CaptureError::BadRequest),
            (r#"{"cmd":"capture","exposure_us":1,"stock_gain":401}"#, CaptureError::UnmappedGain),
            (r#"{"cmd":"capture","exposure_us":1,"gain":1,"count":0}"#, CaptureError::BadCount),
            (r#"{"cmd":"capture","exposure_us":1,"gain":1,"count":9}"#, CaptureError::BadCount),
            (r#"{"cmd":"capture","exposure_us":1,"gain":-1}"#, CaptureError::BadGain),
        ] {
            assert_eq!(parse_request(line), Err(want), "{line}");
        }
    }

    #[test]
    fn a_capture_reply_carries_the_frames_little_endian() {
        let mut open = || Ok(Fake { value: 0x0102 });
        let r = handle(&mut open, r#"{"cmd":"capture","exposure_us":10000,"gain":0,"count":2}"#);
        assert_eq!(r.header["ok"], true);
        assert_eq!(r.header["black_ok"], true);
        assert_eq!(r.header["bytes"], 2 * 1920 * 1080 * 2);
        assert_eq!(r.payload.len(), 2 * 1920 * 1080 * 2);
        assert_eq!(&r.payload[..2], &[0x02, 0x01]);
    }

    #[test]
    fn a_device_that_will_not_open_is_a_named_failure() {
        let mut open = || -> Result<Fake, CaptureError> { Err(CaptureError::NoNode) };
        let r = handle(&mut open, r#"{"cmd":"capture","exposure_us":10000,"gain":0}"#);
        assert_eq!(r.header["reason"], "no_node");
        assert!(r.payload.is_empty());
    }

    #[test]
    fn the_device_is_dropped_after_each_capture() {
        use std::cell::Cell;
        thread_local!(static LIVE: Cell<i32> = const { Cell::new(0) });
        struct Counted(Fake);
        impl Drop for Counted {
            fn drop(&mut self) {
                LIVE.with(|l| l.set(l.get() - 1));
            }
        }
        impl Device for Counted {
            fn set_controls(&mut self, a: u32, b: u32) -> Result<(), CaptureError> {
                self.0.set_controls(a, b)
            }
            fn start(&mut self) -> Result<(), CaptureError> {
                self.0.start()
            }
            fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
                self.0.next_frame()
            }
            fn stop(&mut self) {}
        }
        let mut open = || {
            LIVE.with(|l| l.set(l.get() + 1));
            Ok(Counted(Fake { value: 1 }))
        };
        handle(&mut open, r#"{"cmd":"capture","exposure_us":10000,"gain":0}"#);
        assert_eq!(LIVE.with(|l| l.get()), 0, "the camera is released when the reply is built");
    }

    /// A camera whose second frame takes until the client lets go: a long exposure in flight.
    struct Slow {
        abort: Option<Box<dyn Fn() -> bool + Send>>,
        frames: u32,
    }
    impl Device for Slow {
        fn set_controls(&mut self, _: u32, _: u32) -> Result<(), CaptureError> {
            Ok(())
        }
        fn start(&mut self) -> Result<(), CaptureError> {
            Ok(())
        }
        fn set_abort(&mut self, abort: Box<dyn Fn() -> bool + Send>) {
            self.abort = Some(abort);
        }
        fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
            self.frames += 1;
            if self.frames > 1 {
                let abort = self.abort.as_ref().expect("the service gave no way to abort");
                let end = std::time::Instant::now() + Duration::from_secs(20);
                while !abort() {
                    if std::time::Instant::now() > end {
                        return Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![0; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() });
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                return Err(CaptureError::CaptureFailed);
            }
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![0; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
        }
        fn stop(&mut self) {}
    }

    /// A device whose first `refusals` control writes fail, as the sensor's do for a moment after another stream has stopped.
    struct Refusing {
        refusals: u32,
        writes: std::sync::Arc<std::sync::Mutex<u32>>,
    }
    impl Device for Refusing {
        fn set_controls(&mut self, _: u32, _: u32) -> Result<(), CaptureError> {
            let mut n = self.writes.lock().unwrap();
            *n += 1;
            if *n <= self.refusals { Err(CaptureError::CaptureFailed) } else { Ok(()) }
        }
        fn start(&mut self) -> Result<(), CaptureError> {
            Ok(())
        }
        fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![0; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
        }
        fn stop(&mut self) {}
    }

    /// The header a stream request gets from a device that refuses its first `refusals` control writes, and how many it was sent.
    fn start_against(refusals: u32) -> (Value, u32) {
        let (mut client, server) = UnixStream::pair().unwrap();
        let writes: std::sync::Arc<std::sync::Mutex<u32>> = Default::default();
        let seen = writes.clone();
        let service = std::thread::spawn(move || serve_one(&mut || Ok(Refusing { refusals, writes: writes.clone() }), server, &|| false, None, None));
        writeln!(client, r#"{{"cmd":"stream","exposure_us":10000,"gain":0}}"#).unwrap();
        let mut head = String::new();
        BufReader::new(client.try_clone().unwrap()).read_line(&mut head).unwrap();
        drop(client);
        service.join().unwrap();
        let n = *seen.lock().unwrap();
        (serde_json::from_str(head.trim()).unwrap(), n)
    }

    /// Seen on a unit (2026-12-24): a stream that starts a second or two after another has stopped has its first control write refused
    /// (`VIDIOC_S_CTRL`, EIO), and the client was answered `capture_failed` at once; the next try, a moment later, worked.
    #[test]
    fn a_stream_start_writes_the_controls_again_when_the_sensor_refuses_them() {
        let (head, writes) = start_against(2);
        assert_eq!(head["ok"], true, "{head}");
        assert_eq!(writes, 3);
    }

    #[test]
    fn a_sensor_that_keeps_refusing_the_controls_still_fails_the_start() {
        let (head, writes) = start_against(u32::MAX);
        assert_eq!((head["ok"].clone(), head["reason"].clone()), (json!(false), json!("capture_failed")));
        assert_eq!(writes, CONTROL_TRIES);
    }

    /// A live change into the long exposures stops the stream first, so the sensor can refuse the write there too.
    #[test]
    fn a_live_change_into_long_exposures_writes_the_controls_again() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let writes: std::sync::Arc<std::sync::Mutex<u32>> = Default::default();
        let mut dev = Refusing { refusals: 2, writes: writes.clone() };
        writeln!(client, r#"{{"cmd":"set","exposure_us":10000000,"gain":0}}"#).unwrap();
        let (mut lines, mut period) = (exposure_lines(10_000).unwrap(), Duration::ZERO);
        apply_settings(&mut dev, &mut server, &mut Vec::new(), &mut period, &mut Vec::new(), &mut lines);
        assert_eq!(*writes.lock().unwrap(), 3);
        assert_eq!(lines, exposure_lines(10_000_000).unwrap());
    }

    #[test]
    fn a_stream_gives_up_the_exposure_in_flight_when_its_client_hangs_up() {
        let (mut client, server) = UnixStream::pair().unwrap();
        let service = std::thread::spawn(move || serve_one(&mut || Ok(Slow { abort: None, frames: 0 }), server, &|| false, None, None));
        writeln!(client, r#"{{"cmd":"stream","exposure_us":10000,"gain":0}}"#).unwrap();
        let mut head = String::new();
        BufReader::new(client.try_clone().unwrap()).read_line(&mut head).unwrap();
        // the header is out and the next exposure is under way; the client leaves, and the camera must come free long before it ends
        std::thread::sleep(Duration::from_millis(100));
        drop(client);
        let t = std::time::Instant::now();
        service.join().unwrap();
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    }

    #[test]
    fn a_capture_whose_client_left_is_given_up() {
        let (mut client, server) = UnixStream::pair().unwrap();
        let service = std::thread::spawn(move || serve_one(&mut || Ok(Slow { abort: None, frames: 0 }), server, &|| false, None, None));
        writeln!(client, r#"{{"cmd":"capture","exposure_us":10000,"gain":0}}"#).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        drop(client);
        let t = std::time::Instant::now();
        service.join().unwrap();
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    }

    #[test]
    fn a_capture_that_asks_is_told_when_it_is_taken_up() {
        let (mut client, server) = UnixStream::pair().unwrap();
        let service = std::thread::spawn(move || serve_one(&mut || Ok(Fake { value: 1 }), server, &|| false, None, None));
        writeln!(client, r#"{{"cmd":"capture","exposure_us":10000,"gain":0,"ack":true}}"#).unwrap();
        let mut r = BufReader::new(client);
        let (mut first, mut second) = (String::new(), String::new());
        r.read_line(&mut first).unwrap();
        r.read_line(&mut second).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&first).unwrap(), json!({"begun": true}));
        assert_eq!(serde_json::from_str::<Value>(&second).unwrap()["ok"], true);
        r.read_to_end(&mut Vec::new()).unwrap();
        service.join().unwrap();
    }

    /// A collector that answers 200 to every request and keeps the bodies it was sent.
    fn collector() -> (std::net::SocketAddr, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let bodies: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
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

    fn spans_of(bodies: &std::sync::Mutex<Vec<String>>) -> Vec<Value> {
        bodies
            .lock()
            .unwrap()
            .iter()
            .flat_map(|b| serde_json::from_str::<Value>(b).unwrap()["resourceSpans"][0]["scopeSpans"][0]["spans"].as_array().unwrap().clone())
            .collect()
    }

    fn attr<'a>(span: &'a Value, key: &str) -> Option<&'a Value> {
        span["attributes"].as_array()?.iter().find(|a| a["key"] == key).map(|a| &a["value"])
    }

    #[test]
    fn a_capture_is_a_span_with_its_settings_and_a_failed_one_is_marked() {
        let (addr, bodies) = collector();
        let tracer = freestar_telemetry::Tracer::from_endpoint(Some(&format!("http://{addr}")), "freestar-camerad", "test").unwrap();
        for open_ok in [true, false] {
            let (mut client, server) = UnixStream::pair().unwrap();
            let t = tracer.clone();
            let service = std::thread::spawn(move || {
                if open_ok {
                    serve_one(&mut || Ok(Fake { value: 1 }), server, &|| false, None, Some(&t))
                } else {
                    serve_one(&mut || -> Result<Fake, CaptureError> { Err(CaptureError::NoNode) }, server, &|| false, None, Some(&t))
                }
            });
            writeln!(client, r#"{{"cmd":"capture","exposure_us":10000,"gain":0,"count":2}}"#).unwrap();
            let mut all = Vec::new();
            client.read_to_end(&mut all).unwrap();
            service.join().unwrap();
        }
        tracer.flush();
        let spans = spans_of(&bodies);
        assert_eq!(spans.len(), 2, "{spans:?}");
        assert!(spans.iter().all(|s| s["name"] == "capture" && attr(s, "exposure_us").is_some_and(|v| v["intValue"] == "10000") && attr(s, "count").is_some_and(|v| v["intValue"] == "2")), "{spans:?}");
        assert_eq!(spans.iter().filter(|s| s["status"]["code"] == 2).count(), 1, "only the capture that could not open is failed: {spans:?}");
    }

    #[test]
    fn a_stream_is_one_span_with_its_frame_count_and_a_ping_is_none() {
        let (addr, bodies) = collector();
        let tracer = freestar_telemetry::Tracer::from_endpoint(Some(&format!("http://{addr}")), "freestar-camerad", "test").unwrap();
        let (mut client, server) = UnixStream::pair().unwrap();
        let t = tracer.clone();
        let service = std::thread::spawn(move || serve_one(&mut || Ok(Fake { value: 1 }), server, &|| false, None, Some(&t)));
        writeln!(client, r#"{{"cmd":"stream","exposure_us":10000,"gain":0}}"#).unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let mut head = String::new();
        reader.read_line(&mut head).unwrap();
        let mut frame = vec![0u8; (SENSOR_WIDTH * SENSOR_HEIGHT * 2) as usize];
        for _ in 0..3 {
            reader.read_exact(&mut frame).unwrap();
        }
        drop(reader);
        drop(client);
        service.join().unwrap();
        let (mut client, server) = UnixStream::pair().unwrap();
        let t = tracer.clone();
        let ping = std::thread::spawn(move || serve_one(&mut || Ok(Fake { value: 1 }), server, &|| false, None, Some(&t)));
        writeln!(client, r#"{{"cmd":"ping"}}"#).unwrap();
        let mut all = Vec::new();
        client.read_to_end(&mut all).unwrap();
        ping.join().unwrap();
        tracer.flush();
        let spans = spans_of(&bodies);
        assert_eq!(spans.len(), 1, "{spans:?}");
        assert_eq!(spans[0]["name"], "stream");
        assert!(attr(&spans[0], "frames").is_some_and(|v| v["intValue"].as_str().unwrap().parse::<i64>().unwrap() >= 3), "{spans:?}");
        assert!(attr(&spans[0], "gain").is_some() && attr(&spans[0], "exposure_us").is_some());
    }

    #[test]
    fn a_client_that_sends_a_setting_is_not_a_client_that_left() {
        let (mut client, server) = UnixStream::pair().unwrap();
        assert!(!peer_gone(&server));
        writeln!(client, r#"{{"cmd":"set","period_us":1000}}"#).unwrap();
        assert!(!peer_gone(&server), "data waiting is not a hang-up");
        drop(client);
        // only Linux sees a hang-up with data still unread; the host's fallback cannot
        assert_eq!(peer_gone(&server), cfg!(target_os = "linux"));
        let (client, server) = UnixStream::pair().unwrap();
        drop(client);
        assert!(peer_gone(&server));
    }
}
