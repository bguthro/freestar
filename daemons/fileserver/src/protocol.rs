// SPDX-License-Identifier: GPL-3.0-or-later
//! The pure protocol layer: no sockets. Rule numbers are seestar-spec's
//! `spec/media/files-and-album.md` (R18 to R19d, R15); see daemons/fileserver/spec.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const MAX_HEAD: usize = 8192;
pub const MAX_HEADERS: usize = 32;
/// Body chunk size (firmware 9.75; 9.31 used 4096).
pub const CHUNK: usize = 32768;
pub const MAX_UPLOAD_FILE: u64 = 64 << 20;
pub const MAX_UPLOAD_DIR: u64 = 128 << 20;
pub const DEFAULT_RATE: u64 = 1_048_576;
const MIN_RATE: u64 = 65536;
const MAX_RATE: u64 = 67_108_864;

/// A path that leaves the base directory, or cannot be one (R19a step 1).
#[derive(Debug, PartialEq, Eq)]
pub struct Forbidden;

fn hexval(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decode `%XX` once. A `%` not followed by two hex digits stays a literal `%`.
fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let pair = b.get(i + 1).copied().and_then(hexval).zip(b.get(i + 2).copied().and_then(hexval));
        match (b[i], pair) {
            (b'%', Some((h, l))) => {
                out.push(h << 4 | l);
                i += 3;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    out
}

/// The path a URL names under `base`, purely lexically (R19a). The query string is the
/// caller's to strip. Decodes once; refuses NUL, a backslash, invalid UTF-8 and any `..`
/// segment (a decoded `..%2f` is a `..` segment too).
pub fn resolve(base: &Path, url_path: &str) -> Result<PathBuf, Forbidden> {
    let decoded = String::from_utf8(percent_decode(url_path)).map_err(|_| Forbidden)?;
    if decoded.contains('\0') || decoded.contains('\\') {
        return Err(Forbidden);
    }
    let mut p = base.to_path_buf();
    for seg in decoded.split('/') {
        match seg {
            "" | "." => {}
            ".." => return Err(Forbidden),
            s => p.push(s),
        }
    }
    Ok(p)
}

/// Whether `p`, with every symlink resolved, is still under `base`. False when `p` cannot be resolved.
pub fn contained(base: &Path, p: &Path) -> bool {
    match (base.canonicalize(), p.canonicalize()) {
        (Ok(b), Ok(p)) => p.starts_with(&b),
        _ => false,
    }
}

/// R19a step 4: the resolved path, the decimal size and the decimal mtime in seconds, concatenated, unquoted.
pub fn etag(path: &Path, size: u64, mtime_secs: u64) -> String {
    format!("{}{}{}", path.display(), size, mtime_secs)
}

#[derive(Debug, PartialEq, Eq)]
pub enum RangeSpec {
    Full,
    /// Inclusive byte positions, both inside the file.
    Partial { start: u64, end: u64 },
    Unsatisfiable,
}

fn digits(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// R19a step 5. A single `bytes=` range is honoured; anything malformed, or several ranges, is
/// ignored (RFC 9110 allows it) and the whole file is sent; a different `If-Range` validator
/// discards the range.
pub fn parse_range(range: Option<&str>, if_range: Option<&str>, current_etag: &str, size: u64) -> RangeSpec {
    let Some(h) = range else { return RangeSpec::Full };
    if if_range.is_some_and(|v| v != current_etag) {
        return RangeSpec::Full;
    }
    let Some(spec) = h.strip_prefix("bytes=") else { return RangeSpec::Full };
    if spec.contains(',') {
        return RangeSpec::Full;
    }
    let Some((a, b)) = spec.split_once('-') else { return RangeSpec::Full };
    if a.is_empty() {
        let Some(n) = digits(b) else { return RangeSpec::Full };
        if n == 0 || size == 0 {
            return RangeSpec::Unsatisfiable;
        }
        let n = n.min(size);
        return RangeSpec::Partial { start: size - n, end: size - 1 };
    }
    let Some(start) = digits(a) else { return RangeSpec::Full };
    let end = if b.is_empty() {
        None
    } else {
        match digits(b) {
            Some(e) if e >= start => Some(e),
            _ => return RangeSpec::Full,
        }
    };
    if start >= size {
        return RangeSpec::Unsatisfiable;
    }
    RangeSpec::Partial { start, end: end.map_or(size - 1, |e| e.min(size - 1)) }
}

/// R15: the contents of the rate-limit file. `None` means no limiting (the file is missing or
/// unreadable); a value that is not a decimal integer in 65536..=67108864 falls back to 1048576.
/// Trailing whitespace is allowed.
pub fn parse_rate_limit(contents: io::Result<Vec<u8>>) -> Option<u64> {
    let b = contents.ok()?;
    let Ok(s) = std::str::from_utf8(&b) else { return Some(DEFAULT_RATE) };
    match digits(s.trim_end()) {
        Some(v) if (MIN_RATE..=MAX_RATE).contains(&v) => Some(v),
        _ => Some(DEFAULT_RATE),
    }
}

/// A token bucket of capacity rate/20 bytes. `wait_for` says how long to sleep before sending
/// `bytes`; a chunk larger than the capacity runs the bucket into debt, which is paid back as time.
pub struct Bucket {
    rate: f64,
    cap: f64,
    tokens: f64,
    last: Instant,
}

impl Bucket {
    pub fn new(rate: u64, now: Instant) -> Bucket {
        let cap = rate as f64 / 20.0;
        Bucket { rate: rate as f64, cap, tokens: cap, last: now }
    }

    pub fn wait_for(&mut self, bytes: usize, now: Instant) -> Duration {
        if now > self.last {
            let el = (now - self.last).as_secs_f64();
            self.tokens = (self.tokens + el * self.rate).min(self.cap);
            self.last = now;
        }
        self.tokens -= bytes as f64;
        if self.tokens >= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(-self.tokens / self.rate)
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct FilePart {
    pub filename: String,
    pub len: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum MultipartError {
    /// The body has no part named `file`.
    NoFile,
    /// Not a well-formed multipart body.
    Malformed,
    /// The file part's name is empty, hidden or holds a separator.
    BadName,
    TooLarge,
    Io,
}

/// The boundary of a `multipart/form-data` Content-Type, if it has one.
pub fn multipart_boundary(content_type: &str) -> Option<String> {
    let mut parts = content_type.split(';');
    if !parts.next()?.trim().eq_ignore_ascii_case("multipart/form-data") {
        return None;
    }
    for p in parts {
        if let Some((k, v)) = p.trim().split_once('=') {
            if k.trim().eq_ignore_ascii_case("boundary") {
                let v = v.trim().trim_matches('"');
                return if v.is_empty() || v.len() > 200 { None } else { Some(v.to_string()) };
            }
        }
    }
    None
}

const PART_HEAD_MAX: usize = 8192;

struct Src<R> {
    r: R,
    buf: Vec<u8>,
    eof: bool,
}

impl<R: Read> Src<R> {
    /// Read more into the buffer; false at end of input.
    fn fill(&mut self) -> Result<bool, MultipartError> {
        if self.eof {
            return Ok(false);
        }
        let mut tmp = [0u8; 8192];
        loop {
            match self.r.read(&mut tmp) {
                Ok(0) => {
                    self.eof = true;
                    return Ok(false);
                }
                Ok(n) => {
                    self.buf.extend_from_slice(&tmp[..n]);
                    return Ok(true);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(MultipartError::Io),
            }
        }
    }

    /// Move content up to the next delimiter (`delim` is CRLF, `--`, boundary) to `sink`, if any,
    /// counting at most `limit` bytes into it. On return the buffer starts with the delimiter's
    /// two following bytes. A delimiter must be followed by `--` or CRLF; otherwise it is content.
    fn scan(&mut self, delim: &[u8], mut sink: Option<&mut dyn Write>, limit: u64) -> Result<u64, MultipartError> {
        let mut total = 0u64;
        let mut emit = |data: &[u8], total: &mut u64| -> Result<(), MultipartError> {
            if let Some(w) = sink.as_deref_mut() {
                let room = limit.saturating_sub(*total) as usize;
                let take = data.len().min(room);
                w.write_all(&data[..take]).map_err(|_| MultipartError::Io)?;
                *total += take as u64;
                if take < data.len() {
                    return Err(MultipartError::TooLarge);
                }
            }
            Ok(())
        };
        loop {
            match self.buf.windows(delim.len()).position(|w| w == delim) {
                Some(i) if self.buf.len() >= i + delim.len() + 2 => {
                    let follow = &self.buf[i + delim.len()..i + delim.len() + 2];
                    if follow == b"--" || follow == b"\r\n" {
                        emit(&self.buf[..i], &mut total)?;
                        self.buf.drain(..i + delim.len());
                        return Ok(total);
                    }
                    emit(&self.buf[..i + 1], &mut total)?; // looked like a delimiter, was content
                    self.buf.drain(..i + 1);
                }
                Some(i) => {
                    // the two bytes after the delimiter have not arrived
                    emit(&self.buf[..i], &mut total)?;
                    self.buf.drain(..i);
                    if !self.fill()? {
                        return Err(MultipartError::Malformed);
                    }
                }
                None => {
                    let safe = self.buf.len().saturating_sub(delim.len() + 1);
                    emit(&self.buf[..safe], &mut total)?;
                    self.buf.drain(..safe);
                    if !self.fill()? {
                        return Err(MultipartError::Malformed);
                    }
                }
            }
        }
    }
}

fn disposition_params(headers: &str) -> (Option<String>, Option<String>) {
    let (mut name, mut filename) = (None, None);
    for line in headers.split("\r\n") {
        let Some((k, v)) = line.split_once(':') else { continue };
        if !k.trim().eq_ignore_ascii_case("content-disposition") {
            continue;
        }
        for p in v.split(';').skip(1) {
            if let Some((pk, pv)) = p.trim().split_once('=') {
                let pv = pv.trim().trim_matches('"').to_string();
                match pk.trim().to_ascii_lowercase().as_str() {
                    "name" => name = Some(pv),
                    "filename" => filename = Some(pv),
                    _ => {}
                }
            }
        }
    }
    (name, filename)
}

fn safe_filename(n: &str) -> bool {
    !n.is_empty() && n.len() <= 255 && !n.starts_with('.') && !n.contains(['/', '\\', '\0'])
}

/// Stream the first part named `file` of a multipart body to `out`, never holding more than a
/// few KiB. At most `limit` bytes are written; a longer part is `TooLarge`.
pub fn read_file_part<R: Read, W: Write>(r: R, boundary: &str, limit: u64, mut out: W) -> Result<FilePart, MultipartError> {
    let delim = format!("\r\n--{boundary}").into_bytes();
    // a virtual CRLF in front makes the first boundary line match like every other
    let mut src = Src { r, buf: b"\r\n".to_vec(), eof: false };
    src.scan(&delim, None, 0)?; // the preamble, then the first delimiter
    loop {
        // the buffer starts with the two bytes after a delimiter
        while src.buf.len() < 2 {
            if !src.fill()? {
                return Err(MultipartError::Malformed);
            }
        }
        if &src.buf[..2] == b"--" {
            return Err(MultipartError::NoFile); // the closing delimiter, and no file part
        }
        src.buf.drain(..2); // CRLF after the boundary
        // part headers, up to the blank line
        let end = loop {
            if let Some(i) = src.buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i;
            }
            if src.buf.len() > PART_HEAD_MAX || !src.fill()? {
                return Err(MultipartError::Malformed);
            }
        };
        let headers = String::from_utf8_lossy(&src.buf[..end]).into_owned();
        src.buf.drain(..end + 4);
        let (name, filename) = disposition_params(&headers);
        // an empty part has its delimiter right here, with no CRLF left in front of it
        let bare = &delim[2..];
        while src.buf.len() < bare.len() + 2 && !src.eof {
            if !src.fill()? {
                break;
            }
        }
        if src.buf.starts_with(bare) && src.buf.len() >= bare.len() + 2 && (&src.buf[bare.len()..bare.len() + 2] == b"--" || &src.buf[bare.len()..bare.len() + 2] == b"\r\n") {
            src.buf.splice(0..0, b"\r\n".iter().copied());
        }
        if name.as_deref() == Some("file") {
            let filename = filename.filter(|n| safe_filename(n)).ok_or(MultipartError::BadName)?;
            let len = src.scan(&delim, Some(&mut out), limit)?;
            return Ok(FilePart { filename, len });
        }
        src.scan(&delim, None, 0)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    fn base() -> PathBuf {
        PathBuf::from("/boot/Image")
    }

    #[test]
    fn resolve_joins_plain_paths() {
        assert_eq!(resolve(&base(), "/MyWorks/a%20b.jpg").unwrap(), base().join("MyWorks").join("a b.jpg"));
        assert_eq!(resolve(&base(), "").unwrap(), base());
        assert_eq!(resolve(&base(), "/").unwrap(), base());
        assert_eq!(resolve(&base(), "//a/./b").unwrap(), base().join("a").join("b"));
    }

    #[test]
    fn resolve_refuses_traversal() {
        for p in ["/../x", "/a/../../x", "/%2e%2e/x", "/a/%2E%2E/x", "/a\\b", "/a%00b", "/a%5cb", "/%ff", "/..%2fx", "/a/..", ".."] {
            assert!(resolve(&base(), p).is_err(), "{p} must be refused");
        }
        // decoded once only: this is a directory literally named "%2e%2e"
        assert_eq!(resolve(&base(), "/%252e%252e/x").unwrap(), base().join("%2e%2e").join("x"));
        // a lone % is literal
        assert_eq!(resolve(&base(), "/100%").unwrap(), base().join("100%"));
    }

    #[test]
    fn contained_rejects_symlink_escape() {
        let d = std::env::temp_dir().join(format!("fsf-cont-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("root/sub")).unwrap();
        std::fs::write(d.join("root/sub/f"), b"x").unwrap();
        std::os::unix::fs::symlink("/", d.join("root/link")).unwrap();
        let root = d.join("root");
        assert!(contained(&root, &root.join("sub/f")));
        assert!(!contained(&root, &root.join("link/etc/hosts")));
        assert!(!contained(&root, &root.join("sub/missing")), "unresolvable is not contained");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn etag_is_path_size_mtime_unquoted() {
        assert_eq!(etag(Path::new("/boot/Image/a.jpg"), 123, 456), "/boot/Image/a.jpg123456");
    }

    #[test]
    fn range_cases() {
        use RangeSpec::*;
        let r = |h: &str| parse_range(Some(h), None, "E", 100);
        assert_eq!(r("bytes=0-9"), Partial { start: 0, end: 9 });
        assert_eq!(r("bytes=90-"), Partial { start: 90, end: 99 });
        assert_eq!(r("bytes=-10"), Partial { start: 90, end: 99 });
        assert_eq!(r("bytes=0-999"), Partial { start: 0, end: 99 });
        assert_eq!(r("bytes=100-"), Unsatisfiable);
        assert_eq!(r("bytes=5-2"), Full);
        assert_eq!(r("bytes=0-1,5-6"), Full);
        assert_eq!(r("items=0-1"), Full);
        assert_eq!(r("bytes=0-99999999999999999999"), Full);
        assert_eq!(r("bytes=-0"), Unsatisfiable);
        assert_eq!(r("bytes=-500"), Partial { start: 0, end: 99 });
        assert_eq!(r("bytes= 3 - 4"), Full, "spaces inside a spec are malformed");
        assert_eq!(parse_range(Some("bytes=0-0"), None, "E", 0), Unsatisfiable);
        assert_eq!(parse_range(None, None, "E", 100), Full);
        // If-Range: a different validator discards the range
        assert_eq!(parse_range(Some("bytes=0-9"), Some("other"), "E", 100), Full);
        assert_eq!(parse_range(Some("bytes=0-9"), Some("E"), "E", 100), Partial { start: 0, end: 9 });
    }

    #[test]
    fn rate_limit_file_cases() {
        let ok = |b: &[u8]| parse_rate_limit(Ok(b.to_vec()));
        assert_eq!(parse_rate_limit(Err(std::io::Error::from(std::io::ErrorKind::NotFound))), None);
        assert_eq!(ok(b"131072\n"), Some(131072));
        assert_eq!(ok(b"65536"), Some(65536));
        assert_eq!(ok(b"67108864 \t\n"), Some(67108864));
        for bad in [&b"1"[..], b"99999999999", b"abc", b"", b"\xff", b" 131072", b"65535", b"67108865"] {
            assert_eq!(ok(bad), Some(DEFAULT_RATE), "{bad:?}");
        }
    }

    #[test]
    fn bucket_paces_to_the_rate() {
        let waits = |rate: u64| {
            let mut t = Instant::now();
            let mut b = Bucket::new(rate, t);
            let mut total = Duration::ZERO;
            for _ in 0..10 {
                let w = b.wait_for(32768, t);
                total += w;
                t += w;
            }
            total
        };
        let slow = waits(65536).as_secs_f64();
        assert!((4.5..5.5).contains(&slow), "{slow}");
        assert_eq!(waits(67108864), Duration::ZERO);
    }

    fn body(parts: &str) -> Vec<u8> {
        parts.replace('\n', "\r\n").into_bytes()
    }

    fn read(b: &[u8], limit: u64) -> (Result<FilePart, MultipartError>, Vec<u8>) {
        let mut out = Vec::new();
        let r = read_file_part(Cursor::new(b.to_vec()), "abc", limit, &mut out);
        (r, out)
    }

    #[test]
    fn multipart_reads_the_file_part() {
        let good = body("--abc\nContent-Disposition: form-data; name=\"note\"\n\nhello\n--abc\nContent-Disposition: form-data; name=\"file\"; filename=\"a.bin\"\nContent-Type: application/octet-stream\n\nDATA\n--abc--\n");
        let (r, out) = read(&good, 100);
        assert_eq!(r.unwrap(), FilePart { filename: "a.bin".into(), len: 4 });
        assert_eq!(out, b"DATA");
        // no file part
        let nofile = body("--abc\nContent-Disposition: form-data; name=\"note\"\n\nhello\n--abc--\n");
        assert_eq!(read(&nofile, 100).0.unwrap_err(), MultipartError::NoFile);
        // the closing boundary never arrives
        let open = body("--abc\nContent-Disposition: form-data; name=\"file\"; filename=\"a.bin\"\n\nDATA and no end");
        assert_eq!(read(&open, 100).0.unwrap_err(), MultipartError::Malformed);
        // too large: at most `limit` bytes are written
        let big = body("--abc\nContent-Disposition: form-data; name=\"file\"; filename=\"a.bin\"\n\n0123456789\n--abc--\n");
        let (r, out) = read(&big, 4);
        assert_eq!(r.unwrap_err(), MultipartError::TooLarge);
        assert!(out.len() <= 4, "{}", out.len());
        // hostile file names
        for name in ["a/b", "a\\b", ".hidden", "", "..", "x\u{0}y"] {
            let b = body(&format!("--abc\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\n\nD\n--abc--\n"));
            assert_eq!(read(&b, 100).0.unwrap_err(), MultipartError::BadName, "{name:?}");
        }
        // a "filename" that equals "file" is not the field name
        let b = body("--abc\nContent-Disposition: form-data; name=\"other\"; filename=\"file\"\n\nD\n--abc--\n");
        assert_eq!(read(&b, 100).0.unwrap_err(), MultipartError::NoFile);
        // content that merely resembles the delimiter does not end the part
        let tricky = body("--abc\nContent-Disposition: form-data; name=\"file\"; filename=\"t.bin\"\n\nx\n--ab\n--abcX more\n--abc--\n");
        let (r, out) = read(&tricky, 100);
        assert_eq!(r.unwrap().len, out.len() as u64);
        assert_eq!(out, b"x\r\n--ab\r\n--abcX more");
    }

    #[test]
    fn multipart_empty_part_and_delimiters_that_straddle_reads() {
        let empty = body("--abc\nContent-Disposition: form-data; name=\"file\"; filename=\"e.bin\"\n\n\n--abc--\n");
        let (r, out) = read(&empty, 100);
        assert_eq!(r.unwrap(), FilePart { filename: "e.bin".into(), len: 0 });
        assert!(out.is_empty());
        // every content length around the 8 KiB read size, so the delimiter lands on every offset
        for n in 8100..8300usize {
            let data: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
            let mut b = body("--abc\nContent-Disposition: form-data; name=\"file\"; filename=\"b.bin\"\n\n");
            b.extend_from_slice(&data);
            b.extend_from_slice(b"\r\n--abc--\r\n");
            let (r, out) = read(&b, 1 << 20);
            assert_eq!(r.unwrap().len, n as u64, "n={n}");
            assert_eq!(out, data, "n={n}");
        }
    }

    #[test]
    fn multipart_boundary_is_found() {
        assert_eq!(multipart_boundary("multipart/form-data; boundary=abc").as_deref(), Some("abc"));
        assert_eq!(multipart_boundary("multipart/form-data; boundary=\"a b\"").as_deref(), Some("a b"));
        assert_eq!(multipart_boundary("MULTIPART/FORM-DATA;boundary=xyz; charset=utf-8").as_deref(), Some("xyz"));
        assert_eq!(multipart_boundary("multipart/form-data"), None);
        assert_eq!(multipart_boundary("text/plain; boundary=abc"), None);
        assert_eq!(multipart_boundary("multipart/form-data; boundary="), None);
    }
}
