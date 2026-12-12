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
