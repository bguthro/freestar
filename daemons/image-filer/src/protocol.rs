// SPDX-License-Identifier: GPL-3.0-or-later
//! The pure protocol layer: request lines, parsed requests, reply headers and the observed texts.
//! Nothing here touches a file or a socket.

/// Every text the stock imager sends on 4801, exactly as observed (`docs/validation/image-filer-reference.md`).
pub mod text {
    pub const SERVER_CONNECTED: &str = "server connected!";
    pub const FILE_NOT_EXIST: &str = "file not exist";
    pub const OPEN_FILE_FAILED: &str = "open file failed";
    pub const FIT_FAILED: &str = "fit operation failed";
    pub const INVALID_PARAMS: &str = "invalid params";
    pub const EXPECTED_STRING: &str = "expected string param";
    pub const EXPECTED_INT: &str = "expected int param";
    pub const NO_IMAGE: &str = "no image";
    pub const OUT_OF_LIMIT: &str = "out of limit";
    pub const FAIL_TO_OPERATE: &str = "fail to operate";
    pub const UNKNOWN_METHOD: &str = "unknown mothod"; // the stock spelling
    pub const CANT_PARSE: &str = "can't parse";
    pub const CANT_FIND_ID: &str = "can't find id field";
    pub const CANT_FIND_METHOD: &str = "can't find method field";
    pub const INVALID_ID_TYPE: &str = "invalid id type";
}

/// The longest request line kept; a longer one is discarded up to its terminator.
const MAX_LINE: usize = 64 * 1024;

/// One request line at a time out of a byte stream: CR or LF ends a line, a line of 4 bytes or
/// fewer is ignored, and input with no terminator is never returned (files-and-album R2, image-sockets R3).
pub struct LineReader {
    buf: Vec<u8>,
    discarding: bool,
}

impl LineReader {
    pub fn new() -> Self {
        LineReader { buf: Vec::new(), discarding: false }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for &b in bytes {
            if b == b'\r' || b == b'\n' {
                if self.discarding {
                    self.discarding = false;
                    self.buf.clear();
                } else {
                    let line = std::mem::take(&mut self.buf);
                    if line.len() > 4 {
                        out.push(line);
                    }
                }
            } else if !self.discarding {
                self.buf.push(b);
                if self.buf.len() > MAX_LINE {
                    self.buf.clear();
                    self.discarding = true;
                }
            }
        }
        out
    }
}

impl Default for LineReader {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, PartialEq)]
pub enum Request {
    TestConnection,
    GetImgThumbnail { name: Option<String> },
    GetImgFileInJpg { name: Option<String> },
    GetImgFile { name: Option<String>, offset: i64 },
    GetFitsFile { name: Option<String>, compress: bool },
    GetServerLog,
    GetUserLog,
    GetBatchStackThumbnail { frame_type: Option<String> },
    GetImgPageThumbnail { page: Option<i64> },
}

#[derive(Debug, PartialEq)]
pub struct Parsed {
    pub id: i64,
    pub request: Request,
}

#[derive(Debug, PartialEq)]
pub enum Rejected {
    Error { id: i64, text: &'static str },
}

fn reject(id: i64, text: &'static str) -> Rejected {
    Rejected::Error { id, text }
}

/// A parameter by name (object form) or position (array form, files-and-album R6).
fn param<'a>(params: Option<&'a serde_json::Value>, key: &str, index: usize) -> Option<&'a serde_json::Value> {
    match params? {
        serde_json::Value::Object(o) => o.get(key),
        serde_json::Value::Array(a) => a.get(index),
        _ => None,
    }
}

fn string_param(params: Option<&serde_json::Value>, key: &str, index: usize) -> Option<String> {
    param(params, key, index).and_then(|v| v.as_str()).map(str::to_owned)
}

/// Parse one request line. The checks and texts are those observed on the stock imager: not JSON or not an
/// object is "can't parse"; then the `id` (absent, or not an integer), then the `method` (absent or not a
/// string); an unknown method keeps its request id. All other rejections carry id 0.
pub fn parse(line: &[u8]) -> Result<Parsed, Rejected> {
    let value: serde_json::Value = serde_json::from_slice(line).map_err(|_| reject(0, text::CANT_PARSE))?;
    let obj = value.as_object().ok_or_else(|| reject(0, text::CANT_PARSE))?;
    let id = obj
        .get("id")
        .ok_or_else(|| reject(0, text::CANT_FIND_ID))?
        .as_i64()
        .ok_or_else(|| reject(0, text::INVALID_ID_TYPE))?;
    let method = obj
        .get("method")
        .and_then(|m| m.as_str())
        .ok_or_else(|| reject(0, text::CANT_FIND_METHOD))?;
    let params = obj.get("params");
    let request = match method {
        "test_connection" => Request::TestConnection,
        "get_img_thumbnail" => Request::GetImgThumbnail { name: string_param(params, "name", 0) },
        "get_img_file_in_jpg" => Request::GetImgFileInJpg { name: string_param(params, "name", 0) },
        "get_img_file" => Request::GetImgFile {
            name: string_param(params, "name", 0),
            offset: param(params, "offset", 1).and_then(|v| v.as_i64()).unwrap_or(0),
        },
        "get_fits_file" => Request::GetFitsFile {
            name: string_param(params, "name", 0),
            compress: match param(params, "compress", 1) {
                Some(serde_json::Value::Bool(b)) => *b,
                Some(v) => v.as_i64().map(|n| n != 0).unwrap_or(true),
                None => true,
            },
        },
        "get_server_log" => Request::GetServerLog,
        "get_user_log" => Request::GetUserLog,
        "get_batch_stack_thumbnail" => {
            Request::GetBatchStackThumbnail { frame_type: string_param(params, "frame_type", 0) }
        }
        "get_img_page_thumbnail" => Request::GetImgPageThumbnail {
            page: param(params, "page", 0).and_then(|v| v.as_i64()),
        },
        _ => return Err(reject(id, text::UNKNOWN_METHOD)),
    };
    Ok(Parsed { id, request })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReplyKind {
    TextOk,
    TextError,
    File { compressed: bool },
    Jpeg,
    /// The raw pixels of a FITS file, one plane or three.
    Pixels { color: bool },
}

/// The 80-byte reply header (image-sockets "Reply framing"), with the values observed on the stock imager:
/// hfd 1000 and an image id (-1 for files, 1 for JPEGs) on binary replies, zeros on text.
pub fn encode_header(
    kind: ReplyKind,
    payload_len: u32,
    first: u8,
    last: u8,
    id: i64,
    width: u16,
    height: u16,
) -> [u8; 80] {
    let (img_type, data_type, hfd, image_id): (u8, u8, u16, i16) = match kind {
        ReplyKind::TextOk => (0, 0, 0, 0),
        ReplyKind::TextError => (0, 1, 0, 0),
        ReplyKind::File { compressed } => (6, if compressed { 3 } else { 2 }, 1000, -1),
        ReplyKind::Jpeg => (4, 2, 1000, 1),
        ReplyKind::Pixels { color } => (if color { 5 } else { 1 }, 2, 1000, 1),
    };
    let (first, last) = if payload_len == 0 { (0, 0) } else { (first, last) };
    let mut h = [0u8; 80];
    h[0..2].copy_from_slice(&0x03C3u16.to_be_bytes());
    h[2..4].copy_from_slice(&2u16.to_be_bytes());
    h[4..6].copy_from_slice(&80u16.to_be_bytes());
    h[6..10].copy_from_slice(&payload_len.to_be_bytes());
    h[10] = first;
    h[11] = last;
    h[13] = img_type;
    h[14] = data_type;
    h[15] = (id & 0xff) as u8;
    h[16..18].copy_from_slice(&width.to_be_bytes());
    h[18..20].copy_from_slice(&height.to_be_bytes());
    h[24..26].copy_from_slice(&hfd.to_be_bytes());
    h[28..30].copy_from_slice(&image_id.to_be_bytes());
    h
}

/// A complete text reply: header and payload.
pub fn text_reply(kind: ReplyKind, id: i64, text: &str) -> Vec<u8> {
    let body = text.as_bytes();
    let first = body.first().copied().unwrap_or(0);
    let last = body.last().copied().unwrap_or(0);
    let mut out = encode_header(kind, body.len() as u32, first, last, id, 0, 0).to_vec();
    out.extend_from_slice(body);
    out
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
