// SPDX-License-Identifier: GPL-3.0-or-later
//! The request side of `freestar-solved`: one JSON line in, one JSON line out.
//!
//! Request: `{"id": any, "frame": "/abs/path.fit", "hint": [ra, dec], "annotate": bool, "max_stars": n}`; only `frame`
//! is required. Reply: the same JSON `freestar-solve` prints for the frame, with the request's `id` added when it had
//! one. A request that cannot be served gets `{"ok": false, "reason": ...}` with one of the `REASON_*` strings here.
//! Frames are read only, and only from under the allowed roots; replies never carry header values.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::solve::{RunOptions, Solver};

/// The request was not one JSON object of the shape above.
pub const REASON_BAD_REQUEST: &str = "bad_request";
/// The frame path is relative, climbs with `..`, or lies outside the allowed roots.
pub const REASON_FORBIDDEN_PATH: &str = "forbidden_path";
/// The frame path is allowed but names no file.
pub const REASON_NO_SUCH_FRAME: &str = "no_such_frame";
/// The most bytes in one request line.
pub const MAX_LINE: usize = 4096;
/// The most connections served at once.
pub const MAX_CONNECTIONS: usize = 4;
/// A client that sends nothing for this long is dropped.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

fn refusal(id: Option<&Value>, reason: &str) -> String {
    let mut m = Map::new();
    m.insert("ok".into(), json!(false));
    m.insert("reason".into(), json!(reason));
    if let Some(id) = id {
        m.insert("id".into(), id.clone());
    }
    Value::Object(m).to_string()
}

/// The frame path to open, or the reason to refuse it. `roots` are directories; every path is checked lexically
/// first (absolute, no `..`), then again after symlinks resolve, so a link inside a root cannot lead out of it.
fn allowed_path(frame: &str, roots: &[PathBuf]) -> Result<PathBuf, &'static str> {
    let path = Path::new(frame);
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(REASON_FORBIDDEN_PATH);
    }
    if !roots.iter().any(|r| path.starts_with(r)) {
        return Err(REASON_FORBIDDEN_PATH);
    }
    match path.canonicalize() {
        Ok(real) => {
            let inside = roots.iter().any(|r| r.canonicalize().map(|r| real.starts_with(r)).unwrap_or(false));
            if inside { Ok(real) } else { Err(REASON_FORBIDDEN_PATH) }
        }
        Err(_) => Err(REASON_NO_SUCH_FRAME),
    }
}

/// Serves one request line. `base` supplies the tile directory and defaults; the request may override the hint,
/// `annotate` and `max_stars`.
pub fn handle(solver: &mut Solver, base: &RunOptions, roots: &[PathBuf], line: &str) -> String {
    let Ok(Value::Object(req)) = serde_json::from_str::<Value>(line) else {
        return refusal(None, REASON_BAD_REQUEST);
    };
    let id = req.get("id");
    let Some(frame) = req.get("frame").and_then(Value::as_str) else {
        return refusal(id, REASON_BAD_REQUEST);
    };
    let mut opts = base.clone();
    if let Some(h) = req.get("hint") {
        let pair = h.as_array().filter(|a| a.len() == 2).map(|a| (a[0].as_f64(), a[1].as_f64()));
        match pair {
            Some((Some(ra), Some(dec))) if (0.0..360.0).contains(&ra) && (-90.0..=90.0).contains(&dec) => {
                opts.hint = Some((ra, dec))
            }
            _ => return refusal(id, REASON_BAD_REQUEST),
        }
    }
    if let Some(a) = req.get("annotate") {
        match a.as_bool() {
            Some(b) => opts.annotate = b,
            None => return refusal(id, REASON_BAD_REQUEST),
        }
    }
    if let Some(n) = req.get("max_stars") {
        match n.as_u64().filter(|&n| (1..=1000).contains(&n)) {
            Some(n) => opts.max_stars = n as usize,
            None => return refusal(id, REASON_BAD_REQUEST),
        }
    }
    let path = match allowed_path(frame, roots) {
        Ok(p) => p,
        Err(reason) => return refusal(id, reason),
    };
    let report = solver.solve_file(&path, &opts);
    let mut v: Value = serde_json::from_str(&report.to_json()).expect("a report is JSON");
    if let (Some(id), Some(m)) = (id, v.as_object_mut()) {
        m.insert("id".into(), id.clone());
    }
    v.to_string()
}

/// Reads one line of at most `MAX_LINE` bytes. `Ok(None)` at end of input; an over-long line is an error.
fn read_request<R: BufRead>(r: &mut R) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    let n = r.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > MAX_LINE {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "request line too long"));
    }
    Ok(Some(String::from_utf8_lossy(&buf).trim().to_string()))
}

/// Serves requests from one connection until it closes, idles out, or sends an over-long line.
pub fn serve_connection(stream: TcpStream, solver: &Mutex<Solver>, base: &RunOptions, roots: &[PathBuf]) {
    let _ = stream.set_read_timeout(Some(IDLE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IDLE_TIMEOUT));
    let Ok(mut out) = stream.try_clone() else { return };
    let mut input = BufReader::new(stream);
    while let Ok(Some(line)) = read_request(&mut input) {
        if line.is_empty() {
            continue;
        }
        let reply = {
            let mut s = solver.lock().unwrap_or_else(|e| e.into_inner());
            handle(&mut s, base, roots, &line)
        };
        if writeln!(out, "{reply}").is_err() {
            return;
        }
    }
}

/// Accepts connections forever, one thread each, at most `MAX_CONNECTIONS` at once; a further one is closed.
pub fn serve(listener: TcpListener, solver: Solver, base: RunOptions, roots: Vec<PathBuf>) {
    let solver = Arc::new(Mutex::new(solver));
    let (base, roots) = (Arc::new(base), Arc::new(roots));
    let active = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming().flatten() {
        if active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            active.fetch_sub(1, Ordering::SeqCst);
            continue; // dropped: closed
        }
        let (solver, base, roots, active) = (solver.clone(), base.clone(), roots.clone(), active.clone());
        std::thread::spawn(move || {
            serve_connection(stream, &solver, &base, &roots);
            active.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fits::test_util::{card, fits_bytes};

    struct Env {
        root: PathBuf,
        solver: Solver,
        opts: RunOptions,
    }

    fn env(name: &str) -> Env {
        let root = std::env::temp_dir().join(format!("freestar-serve-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let index = r#"{"version": 1, "catalog": "Gaia DR3", "mag_limit": 12.0, "fov_min_deg": 0.6, "fov_max_deg": 1.4,
            "tiles": [{"id": "n8-0001", "ra_deg": 270.0, "dec_deg": -24.0, "radius_deg": 8.5, "file": "n8-0001.npz"}]}"#;
        std::fs::write(root.join("tiles.json"), index).unwrap();
        let solver = Solver::new(&root).unwrap();
        let opts = RunOptions { tiles_dir: root.clone(), ..RunOptions::default() };
        Env { root, solver, opts }
    }

    fn ask(e: &mut Env, line: &str) -> Value {
        let roots = vec![e.root.clone()];
        serde_json::from_str(&handle(&mut e.solver, &e.opts, &roots, line)).unwrap()
    }

    /// A blank frame without RA/Dec cards: it reads, then is refused as `no_hint`.
    fn blank_frame(root: &Path, name: &str) -> PathBuf {
        let cards = vec![card("SIMPLE", "T"), card("BITPIX", "16"), card("NAXIS", "2"), card("NAXIS1", "1080"), card("NAXIS2", "1920"),
            card("BZERO", "32768")];
        let refs: Vec<&str> = cards.iter().map(String::as_str).collect();
        let p = root.join(name);
        std::fs::write(&p, fits_bytes(&refs, &vec![-32000; 1080 * 1920])).unwrap();
        p
    }

    #[test]
    fn garbage_is_bad_request_and_the_daemon_keeps_going() {
        let mut e = env("garbage");
        for line in ["", "not json", "[1,2]", "42", r#"{"nope": 1}"#, r#"{"frame": 7}"#] {
            let v = ask(&mut e, line);
            assert_eq!((v["ok"].clone(), v["reason"].clone()), (json!(false), json!("bad_request")), "{line}");
        }
    }

    #[test]
    fn bad_options_are_bad_request() {
        let mut e = env("opts");
        let f = blank_frame(&e.root, "a.fit");
        let f = f.to_str().unwrap();
        for extra in [r#""hint": [1]"#, r#""hint": [400, 0]"#, r#""hint": [1, 95]"#, r#""hint": "1,2""#, r#""annotate": "yes""#,
            r#""max_stars": 0"#, r#""max_stars": 100000"#, r#""max_stars": -3"#] {
            let v = ask(&mut e, &format!(r#"{{"frame": "{f}", {extra}}}"#));
            assert_eq!(v["reason"], "bad_request", "{extra}");
        }
    }

    #[test]
    fn paths_outside_the_roots_are_forbidden() {
        let mut e = env("paths");
        let other = std::env::temp_dir().join(format!("freestar-serve-other-{}", std::process::id()));
        std::fs::create_dir_all(&other).unwrap();
        let outside = blank_frame(&other, "x.fit");
        let up = format!("{}/../{}", e.root.display(), outside.file_name().unwrap().to_str().unwrap());
        for p in [outside.to_str().unwrap().to_string(), "relative.fit".into(), up, "/etc/passwd".into()] {
            let v = ask(&mut e, &json!({"frame": p}).to_string());
            assert_eq!(v["reason"], "forbidden_path", "{p}");
        }
    }

    #[test]
    fn a_link_inside_a_root_cannot_lead_out() {
        let mut e = env("link");
        let other = std::env::temp_dir().join(format!("freestar-serve-linkto-{}", std::process::id()));
        std::fs::create_dir_all(&other).unwrap();
        let target = blank_frame(&other, "t.fit");
        let link = e.root.join("link.fit");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let v = ask(&mut e, &json!({"frame": link}).to_string());
        assert_eq!(v["reason"], "forbidden_path");
    }

    #[test]
    fn a_missing_frame_under_a_root_is_no_such_frame() {
        let mut e = env("missing");
        let p = e.root.join("absent.fit");
        let v = ask(&mut e, &json!({"frame": p}).to_string());
        assert_eq!(v["reason"], "no_such_frame");
    }

    #[test]
    fn a_frame_is_solved_like_the_command_and_the_id_comes_back() {
        let mut e = env("solve");
        let p = blank_frame(&e.root, "b.fit");
        let v = ask(&mut e, &json!({"id": {"n": 7}, "frame": p}).to_string());
        assert_eq!(v["ok"], false);
        assert_eq!(v["reason"], "no_hint");
        assert_eq!(v["file"], "b.fit");
        assert_eq!(v["id"], json!({"n": 7}));
        let garbage = std::fs::write(e.root.join("c.fit"), b"not fits").map(|_| e.root.join("c.fit")).unwrap();
        let v = ask(&mut e, &json!({"frame": garbage}).to_string());
        assert_eq!(v["reason"], "bad_fits");
        assert!(v.get("id").is_none());
    }

    #[test]
    fn a_request_hint_overrides_the_header() {
        let mut e = env("hint");
        let p = blank_frame(&e.root, "d.fit");
        // The only tile is at RA 270, Dec -24; a hint on the other side of the sky has no tile.
        let v = ask(&mut e, &json!({"frame": p, "hint": [90.0, 60.0]}).to_string());
        assert_eq!(v["reason"], "no_tile");
    }

    #[test]
    fn lines_over_the_limit_end_the_connection() {
        let long = vec![b'a'; MAX_LINE + 10];
        assert!(read_request(&mut &long[..]).is_err());
        let ok = b"{\"frame\":\"/x\"}\nnext\n".to_vec();
        let mut r = &ok[..];
        assert_eq!(read_request(&mut r).unwrap().as_deref(), Some("{\"frame\":\"/x\"}"));
        assert_eq!(read_request(&mut r).unwrap().as_deref(), Some("next"));
        assert_eq!(read_request(&mut r).unwrap(), None);
    }

    #[test]
    fn over_tcp_two_clients_are_served_in_turn() {
        use std::io::{BufRead, Write};
        let e = env("tcp");
        let p = blank_frame(&e.root, "e.fit");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (root, opts) = (e.root.clone(), e.opts.clone());
        std::thread::spawn(move || serve(listener, e.solver, opts, vec![root]));
        for i in 0..2 {
            let mut c = TcpStream::connect(addr).unwrap();
            writeln!(c, "{}", json!({"id": i, "frame": p})).unwrap();
            let mut line = String::new();
            BufReader::new(c).read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            assert_eq!((v["id"].clone(), v["reason"].clone()), (json!(i), json!("no_hint")));
        }
    }
}
