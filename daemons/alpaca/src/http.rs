// SPDX-License-Identifier: GPL-3.0-or-later
//! As much HTTP/1.1 as Alpaca uses: GET with a query, PUT with a form body, keep-alive.
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// The request line and headers, and the body, each at most this long.
const LIMIT: usize = 8192;
/// From a request's first byte to its last.
const DEADLINE: Duration = Duration::from_secs(10);
/// An idle connection is closed after this.
pub const IDLE: Duration = Duration::from_secs(30);

pub struct Request {
    pub method: String,
    pub path: String,
    /// Names in lower case.
    pub params: Vec<(String, String)>,
    /// The client's `Accept` asks for `ImageBytes`.
    pub imagebytes: bool,
}

impl Request {
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' => match s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                Some(x) => {
                    out.push(x);
                    i += 2;
                }
                None => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn form(s: &str) -> impl Iterator<Item = (String, String)> + '_ {
    s.split('&').filter(|p| !p.is_empty()).map(|p| {
        let (k, v) = p.split_once('=').unwrap_or((p, ""));
        (decode(k).to_ascii_lowercase(), decode(v))
    })
}

/// A request that is answered 400 and whose connection is dropped.
pub struct Bad;

/// The next request; `Ok(None)` when the client has gone or said nothing.
pub fn read(r: &mut BufReader<TcpStream>) -> Result<Option<Request>, Bad> {
    let _ = r.get_ref().set_read_timeout(Some(IDLE));
    match r.fill_buf() {
        Ok(b) if !b.is_empty() => {}
        _ => return Ok(None),
    }
    let started = Instant::now();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        read_some(r, started)?;
        let buf = r.buffer();
        // take up to and including the blank line, leaving the body
        let mut used = 0;
        for &c in buf {
            head.push(c);
            used += 1;
            if head.ends_with(b"\r\n\r\n") || head.len() > LIMIT {
                break;
            }
        }
        r.consume(used);
        if head.len() > LIMIT {
            return Err(Bad);
        }
    }
    let head = String::from_utf8(head).map_err(|_| Bad)?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next().ok_or(Bad)?.split(' ');
    let (method, target) = (first.next().ok_or(Bad)?.to_string(), first.next().ok_or(Bad)?);
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut params: Vec<_> = form(query).collect();
    let headers: Vec<_> = lines.filter_map(|l| l.split_once(':')).collect();
    let imagebytes = headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("accept") && v.to_ascii_lowercase().contains("application/imagebytes"));
    let length = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim().parse::<usize>());
    let length = match length {
        Some(Ok(n)) if n <= LIMIT => n,
        None if method != "PUT" => 0,
        _ => return Err(Bad),
    };
    let mut body = Vec::new();
    while body.len() < length {
        read_some(r, started)?;
        let n = r.buffer().len().min(length - body.len());
        body.extend_from_slice(&r.buffer()[..n]);
        r.consume(n);
    }
    params.extend(form(&String::from_utf8_lossy(&body)));
    Ok(Some(Request { method, path: path.to_ascii_lowercase(), params, imagebytes }))
}

/// Make sure there is something buffered, within the request's deadline.
fn read_some(r: &mut BufReader<TcpStream>, started: Instant) -> Result<(), Bad> {
    let left = DEADLINE.checked_sub(started.elapsed()).filter(|d| !d.is_zero()).ok_or(Bad)?;
    let _ = r.get_ref().set_read_timeout(Some(left));
    match r.fill_buf() {
        Ok(b) if !b.is_empty() => Ok(()),
        _ => Err(Bad),
    }
}

pub fn write(s: &mut TcpStream, status: u16, kind: &str, body: &[u8]) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Bad Request",
    };
    write!(s, "HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n", body.len())?;
    s.write_all(body)
}
