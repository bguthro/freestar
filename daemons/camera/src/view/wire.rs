//! The 4800 framing as the stock imager speaks it, from the frames observed on the unit and the open ALP client's reader.
//!
//! Every message from the server is an 80-byte header and a payload. Header, big-endian: `03c3` (magic), `0002`, `0050`
//! (header length), size (u32), the payload's first byte and its last byte, `s6` (1 on a frame, else 0), code (0 ok reply,
//! 1 error reply, 2 image), the request id's low byte, width, height, then zeros to byte 24 and three more words
//! (`03e8`, `0001` and a count of the images on the stream, which stock replaces with `ffff` on some images for no reason seen; we count every image and use `ffff` on stacked pictures). Requests are
//! JSON lines ending in CR LF.

use serde_json::Value;

pub const HEADER_LEN: usize = 80;
const MAGIC: u16 = 0x03c3;

/// The reply to a request: code 0, or 1 for an error text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    Ok = 0,
    Error = 1,
    Image = 2,
}

/// `count` is the last header word of an image: stock's count of the images on a stream, `ffff` where there is none.
fn header(size: usize, first: u8, last: u8, code: Code, id: u8, (width, height): (u16, u16), count: u16) -> [u8; HEADER_LEN] {
    let mut h = [0u8; HEADER_LEN];
    h[0..2].copy_from_slice(&MAGIC.to_be_bytes());
    h[2..4].copy_from_slice(&2u16.to_be_bytes());
    h[4..6].copy_from_slice(&(HEADER_LEN as u16).to_be_bytes());
    h[6..10].copy_from_slice(&(size as u32).to_be_bytes());
    h[10] = first;
    h[11] = last;
    h[12..14].copy_from_slice(&(if code == Code::Image { 1u16 } else { 0 }).to_be_bytes());
    h[14] = code as u8;
    h[15] = id;
    h[16..18].copy_from_slice(&width.to_be_bytes());
    h[18..20].copy_from_slice(&height.to_be_bytes());
    if code == Code::Image {
        h[24..26].copy_from_slice(&0x03e8u16.to_be_bytes());
        h[26..28].copy_from_slice(&1u16.to_be_bytes());
        h[28..30].copy_from_slice(&count.to_be_bytes());
    }
    h
}

/// A text reply (header and text) to the request with id `id`.
pub fn reply(code: Code, id: u8, text: &str) -> Vec<u8> {
    let b = text.as_bytes();
    let mut out = header(b.len(), b.first().copied().unwrap_or(0), b.last().copied().unwrap_or(0), code, id, (0, 0), 0).to_vec();
    out.extend_from_slice(b);
    out
}

/// An image message: the header for a `width` by `height` frame of 16-bit little-endian words, then the words.
/// `id` is the id of the `begin_streaming` request that started the stream; `count` numbers the images of that stream.
pub fn image(id: u8, width: u16, height: u16, words: &[u16], count: u16) -> Vec<u8> {
    let size = words.len() * 2;
    let first = words.first().map(|w| w.to_le_bytes()[0]).unwrap_or(0);
    let last = words.last().map(|w| w.to_le_bytes()[1]).unwrap_or(0);
    let mut out = Vec::with_capacity(HEADER_LEN + size);
    out.extend_from_slice(&header(size, first, last, Code::Image, id, (width, height), count));
    for w in words {
        out.extend_from_slice(&w.to_le_bytes());
    }
    out
}

/// What surrounds `raw` in the reply to `get_stacked_img`: an image message whose payload is a zip with one member,
/// `raw_data`, of width x height x RGB little-endian words, which is what the open ALP client reads. The member is stored, not
/// deflated, so the picture itself is sent as it is, without a copy: send the first part, `raw`, then the second.
pub fn stacked(id: u8, width: u16, height: u16, raw: &[u8]) -> (Vec<u8>, Vec<u8>) {
    const NAME: &[u8] = b"raw_data";
    let (size, len) = ((raw.len() as u32).to_le_bytes(), (NAME.len() as u16).to_le_bytes());
    // the fields a member's own header and its directory entry share: version 20, no flags, stored, no date, CRC, sizes, name
    let mut common = vec![20u8, 0, 0, 0, 0, 0, 0, 0, 0x21, 0];
    common.extend_from_slice(&crc32(raw).to_le_bytes());
    common.extend_from_slice(&size);
    common.extend_from_slice(&size);
    common.extend_from_slice(&len);
    let mut local = b"PK\x03\x04".to_vec();
    local.extend_from_slice(&common);
    local.extend_from_slice(&[0, 0]);
    local.extend_from_slice(NAME);
    let directory = local.len() + raw.len();
    let mut tail = b"PK\x01\x02".to_vec();
    tail.extend_from_slice(&[20, 0]);
    tail.extend_from_slice(&common);
    // no extra field, comment, disk number or attributes; the member starts at 0
    tail.extend_from_slice(&[0; 16]);
    tail.extend_from_slice(NAME);
    let entry = (tail.len() as u32).to_le_bytes();
    tail.extend_from_slice(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    tail.extend_from_slice(&entry);
    tail.extend_from_slice(&(directory as u32).to_le_bytes());
    tail.extend_from_slice(&[0, 0]);
    let total = directory + tail.len();
    let mut head = header(total, b'P', tail[tail.len() - 1], Code::Image, id, (width, height), 0xffff).to_vec();
    head.extend_from_slice(&local);
    (head, tail)
}

/// The CRC-32 zip uses.
fn crc32(data: &[u8]) -> u32 {
    let table: [u32; 256] = std::array::from_fn(|n| (0..8).fold(n as u32, |c, _| if c & 1 == 1 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 }));
    !data.iter().fold(!0u32, |c, &b| table[usize::from(c as u8 ^ b)] ^ (c >> 8))
}

/// A parsed request line.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub id: u8,
    pub method: String,
}

/// `None` for a line that is not a JSON object with a method.
pub fn parse_request(line: &str) -> Option<Request> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    let method = v.get("method")?.as_str()?.to_string();
    let id = v.get("id").and_then(Value::as_u64).unwrap_or(0) as u8;
    Some(Request { id, method })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crc_is_zips() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn a_text_reply_matches_what_stock_sent() {
        // Stock's reply to test_connection (id 2), observed on the unit.
        let want = "03c3000200500000001173210000000200000000";
        let r = reply(Code::Ok, 2, "server connected!");
        assert_eq!(r.len(), 80 + 17);
        assert_eq!(hex(&r[..20]), want);
        assert!(r[20..80].iter().all(|b| *b == 0));
        assert_eq!(&r[80..], b"server connected!");
    }

    #[test]
    fn done_and_error_replies_match_stock() {
        assert_eq!(hex(&reply(Code::Ok, 21, "done")[..20]), "03c3000200500000000464650000001500000000");
        assert_eq!(hex(&reply(Code::Error, 21, "unknown mothod")[..20]), "03c300020050 0000000e 7564 0000 01 15 0000 0000".replace(' ', ""));
        assert_eq!(hex(&reply(Code::Ok, 23, "there is no image now")[..20]).len(), 40);
    }

    #[test]
    fn an_image_header_matches_stocks_layout() {
        let words = vec![0x0210u16; 1080 * 1920];
        let m = image(21, 1080, 1920, &words, 0x0114);
        assert_eq!(m.len(), 80 + 4_147_200);
        assert_eq!(hex(&m[..20]), "03c3000200500 03f4800 1002 0001 02 15 0438 0780".replace(' ', ""));
        assert_eq!(hex(&m[20..30]), "00000000 03e8 0001 0114".replace(' ', ""));
        assert_eq!(&m[80..84], &[0x10, 0x02, 0x10, 0x02]);
    }

    #[test]
    fn requests_parse_and_junk_does_not() {
        assert_eq!(parse_request("{\"id\":21,\"method\":\"begin_streaming\"}\r\n"), Some(Request { id: 21, method: "begin_streaming".into() }));
        assert_eq!(parse_request("{\"method\":\"x\"}").unwrap().id, 0);
        assert!(parse_request("nonsense").is_none());
        assert!(parse_request("{\"id\":1}").is_none());
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }
}
