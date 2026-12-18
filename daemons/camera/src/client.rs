//! A client for the camera service: one request, one reply.

use crate::error::CaptureError;
use crate::frame::{RawFrame, SENSOR_HEIGHT, SENSOR_WIDTH};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

fn reason(v: &Value) -> CaptureError {
    match v.get("reason").and_then(Value::as_str) {
        Some("bad_exposure") => CaptureError::BadExposure,
        Some("bad_gain") => CaptureError::BadGain,
        Some("bad_count") => CaptureError::BadCount,
        Some("no_node") => CaptureError::NoNode,
        Some("bad_format") => CaptureError::BadFormat,
        Some("unmapped_gain") => CaptureError::UnmappedGain,
        Some("bad_request") => CaptureError::BadRequest,
        _ => CaptureError::CaptureFailed,
    }
}

/// Takes `count` (1 to 8) frames from the service at `socket`. `wait` bounds the whole call (the exposure times the count, plus margin).
pub fn capture(socket: &Path, exposure_us: u64, gain: u32, count: u32, wait: Duration) -> Result<Vec<RawFrame>, CaptureError> {
    let mut s = UnixStream::connect(socket).map_err(|_| CaptureError::NoNode)?;
    s.set_read_timeout(Some(wait)).map_err(|_| CaptureError::CaptureFailed)?;
    let req = json!({"cmd": "capture", "exposure_us": exposure_us, "gain": gain, "count": count});
    writeln!(s, "{req}").map_err(|_| CaptureError::CaptureFailed)?;
    let mut r = BufReader::new(s);
    let mut line = String::new();
    r.read_line(&mut line).map_err(|_| CaptureError::CaptureFailed)?;
    let head: Value = serde_json::from_str(line.trim()).map_err(|_| CaptureError::CaptureFailed)?;
    if head["ok"] != true {
        return Err(reason(&head));
    }
    let n = head["count"].as_u64().ok_or(CaptureError::CaptureFailed)? as usize;
    let size = (SENSOR_WIDTH * SENSOR_HEIGHT) as usize;
    let mut bytes = vec![0u8; n * size * 2];
    r.read_exact(&mut bytes).map_err(|_| CaptureError::CaptureFailed)?;
    Ok(bytes
        .chunks_exact(size * 2)
        .map(|c| RawFrame {
            width: SENSOR_WIDTH,
            height: SENSOR_HEIGHT,
            data: c.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).collect(),
        })
        .collect())
}

/// A running stream from the service: frames arrive until it is dropped.
pub struct Stream {
    reader: BufReader<UnixStream>,
    pub exposure_us: u64,
    pub gain: u32,
    pub black_ok: bool,
}

impl Stream {
    /// Starts a stream at `exposure_us` and `gain`. The service sends its header once the sensor delivers its first frame.
    pub fn open(socket: &Path, exposure_us: u64, gain: u32, wait: Duration) -> Result<Stream, CaptureError> {
        let mut s = UnixStream::connect(socket).map_err(|_| CaptureError::NoNode)?;
        s.set_read_timeout(Some(wait)).map_err(|_| CaptureError::CaptureFailed)?;
        writeln!(s, "{}", json!({"cmd": "stream", "exposure_us": exposure_us, "gain": gain})).map_err(|_| CaptureError::CaptureFailed)?;
        let mut reader = BufReader::new(s);
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|_| CaptureError::CaptureFailed)?;
        let head: Value = serde_json::from_str(line.trim()).map_err(|_| CaptureError::CaptureFailed)?;
        if head["ok"] != true {
            return Err(reason(&head));
        }
        if head["frame_bytes"].as_u64() != Some((SENSOR_WIDTH * SENSOR_HEIGHT * 2) as u64) {
            return Err(CaptureError::BadFormat);
        }
        Ok(Stream { reader, exposure_us, gain, black_ok: head["black_ok"] == true })
    }

    /// A handle that cuts this stream's connection from another thread: a read in progress ends at once.
    pub fn cancel_handle(&self) -> Result<UnixStream, CaptureError> {
        self.reader.get_ref().try_clone().map_err(|_| CaptureError::CaptureFailed)
    }

    /// New exposure and gain for the running stream; they reach the frames a little later.
    pub fn set(&mut self, exposure_us: u64, gain: u32) -> Result<(), CaptureError> {
        let line = json!({"cmd": "set", "exposure_us": exposure_us, "gain": gain});
        writeln!(self.reader.get_mut(), "{line}").map_err(|_| CaptureError::CaptureFailed)?;
        (self.exposure_us, self.gain) = (exposure_us, gain);
        Ok(())
    }

    /// Asks for at most one frame each `period_us`; the service skips the others.
    pub fn set_period(&mut self, period_us: u64) -> Result<(), CaptureError> {
        writeln!(self.reader.get_mut(), "{}", json!({"cmd": "set", "period_us": period_us})).map_err(|_| CaptureError::CaptureFailed)
    }

    /// The next frame, waiting at most the open's `wait`.
    pub fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
        let size = (SENSOR_WIDTH * SENSOR_HEIGHT) as usize;
        // Read straight into the 16-bit pixels: a second buffer and a pass over it to convert the bytes cost about 20 ms a frame on the unit.
        let mut data = vec![0u16; size];
        // SAFETY: a u16 slice is size * 2 plain bytes with no padding, and every bit pattern is a valid u16.
        let bytes = unsafe { std::slice::from_raw_parts_mut(data.as_mut_ptr().cast::<u8>(), size * 2) };
        self.reader.read_exact(bytes).map_err(|_| CaptureError::CaptureFailed)?;
        // the wire is little-endian; every unit this runs on is too, and a big-endian host swaps the pixels
        if cfg!(target_endian = "big") {
            data.iter_mut().for_each(|v| *v = u16::from_le(*v));
        }
        Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data })
    }
}

/// A stream whose frames are read on a thread of its own, so that reading the next one (4 MB through the socket) overlaps the work
/// on this one. It keeps only the newest: a consumer that is slower than the camera gets the latest frame, never a backlog.
/// The newest frame not given out yet (or the error that ended the stream), and what wakes the consumer.
type Newest = std::sync::Arc<(std::sync::Mutex<Option<Result<RawFrame, CaptureError>>>, std::sync::Condvar)>;

pub struct Latest {
    shared: Newest,
    writer: UnixStream,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Latest {
    pub fn new(mut stream: Stream) -> Result<Latest, CaptureError> {
        let writer = stream.cancel_handle()?;
        let shared = std::sync::Arc::new((std::sync::Mutex::new(None), std::sync::Condvar::new()));
        let theirs = shared.clone();
        let thread = std::thread::spawn(move || loop {
            let frame = stream.next_frame();
            let failed = frame.is_err();
            *theirs.0.lock().unwrap() = Some(frame);
            theirs.1.notify_one();
            if failed {
                break;
            }
        });
        Ok(Latest { shared, writer, thread: Some(thread) })
    }

    /// The newest frame that has not been given out yet, waiting for it if need be; the error that ended the stream.
    pub fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
        let (slot, ready) = &*self.shared;
        let mut slot = slot.lock().unwrap();
        loop {
            if let Some(frame) = slot.take() {
                return frame;
            }
            slot = ready.wait(slot).unwrap();
        }
    }

    fn send(&mut self, line: Value) -> Result<(), CaptureError> {
        writeln!(self.writer, "{line}").map_err(|_| CaptureError::CaptureFailed)
    }

    /// New exposure and gain for the running stream; they reach the frames a little later.
    pub fn set(&mut self, exposure_us: u64, gain: u32) -> Result<(), CaptureError> {
        self.send(json!({"cmd": "set", "exposure_us": exposure_us, "gain": gain}))
    }

    /// Asks for at most one frame each `period_us`; the service skips the others.
    pub fn set_period(&mut self, period_us: u64) -> Result<(), CaptureError> {
        self.send(json!({"cmd": "set", "period_us": period_us}))
    }
}

impl Drop for Latest {
    fn drop(&mut self) {
        // cutting the connection ends the read the thread is in, and the service sees the client leave
        let _ = self.writer.shutdown(std::net::Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
