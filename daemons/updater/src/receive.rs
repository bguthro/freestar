// SPDX-License-Identifier: GPL-3.0-or-later
//! The upload on TCP 4361 (spec R5c, R6, R7, R7a, R7b): raw bytes, no framing,
//! counted to `file_len`, MD5 checked. Nothing here parses the payload.
use crate::protocol::BeginRecv;
use md5::{Digest, Md5};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq)]
pub enum RecvOutcome {
    Complete { path: PathBuf },
    /// The `Receive` state string (R7a): "recv timeout", "recv interrupted",
    /// "md5 verify_fail"; or "fail to create file" (error 258, no event).
    Failed(&'static str),
}

pub fn receive<R: Read>(src: &mut R, b: &BeginRecv, staging: &Path, idle: Duration) -> RecvOutcome {
    let path = staging.join(&b.file_name);
    let mut f = match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
        Ok(f) => f,
        Err(_) => return RecvOutcome::Failed("fail to create file"),
    };
    let fail = |why: &'static str| {
        let _ = std::fs::remove_file(&path);
        RecvOutcome::Failed(why)
    };
    let mut hash = Md5::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut left = b.file_len;
    let mut last = Instant::now();
    while left > 0 {
        let want = buf.len().min(left as usize);
        match src.read(&mut buf[..want]) {
            Ok(0) => return fail("recv interrupted"), // the peer closed early
            Ok(n) => {
                hash.update(&buf[..n]);
                if f.write_all(&buf[..n]).is_err() {
                    return fail("recv interrupted");
                }
                left -= n as u64;
                last = Instant::now();
            }
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                return fail("recv timeout")
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return fail("recv interrupted"),
        }
        if left > 0 && last.elapsed() > idle {
            return fail("recv timeout");
        }
    }
    if f.sync_all().is_err() {
        return fail("recv interrupted");
    }
    let got: String = hash.finalize().iter().map(|x| format!("{x:02x}")).collect();
    if !got.eq_ignore_ascii_case(&b.md5) {
        return fail("md5 verify_fail");
    }
    RecvOutcome::Complete { path }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn md5hex(d: &[u8]) -> String {
        Md5::digest(d).iter().map(|x| format!("{x:02x}")).collect()
    }

    fn begin(data: &[u8]) -> BeginRecv {
        BeginRecv { file_name: "air".into(), file_len: data.len() as u64, md5: md5hex(data), run_update: true }
    }

    /// Yields `data`, then a read timeout (a stalled peer on a socket with a read timeout).
    struct Stall(Cursor<Vec<u8>>);
    impl Read for Stall {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.read(b)?;
            if n == 0 {
                return Err(ErrorKind::WouldBlock.into());
            }
            Ok(n)
        }
    }

    fn dir() -> tempdir::T {
        tempdir::T::new()
    }

    mod tempdir {
        pub struct T(pub std::path::PathBuf);
        impl T {
            pub fn new() -> T {
                let p = std::env::temp_dir().join(format!("fsu-{}-{:?}", std::process::id(), std::thread::current().id()));
                let _ = std::fs::remove_dir_all(&p);
                std::fs::create_dir_all(&p).unwrap();
                T(p)
            }
        }
        impl Drop for T {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    const IDLE: Duration = Duration::from_millis(50);

    #[test]
    fn a_good_upload_lands_in_staging() {
        let d = dir();
        let data = vec![7u8; 200_000];
        let r = receive(&mut Cursor::new(data.clone()), &begin(&data), &d.0, IDLE);
        assert_eq!(r, RecvOutcome::Complete { path: d.0.join("air") });
        assert_eq!(std::fs::read(d.0.join("air")).unwrap(), data);
    }

    #[test]
    fn an_early_close_is_interrupted_and_leaves_no_file() {
        let d = dir();
        let data = vec![1u8; 1000];
        let mut b = begin(&data);
        b.file_len = 2000;
        let r = receive(&mut Cursor::new(data), &b, &d.0, IDLE);
        assert_eq!(r, RecvOutcome::Failed("recv interrupted"));
        assert!(!d.0.join("air").exists());
    }

    #[test]
    fn a_stalled_peer_times_out_and_leaves_no_file() {
        let d = dir();
        let data = vec![1u8; 1000];
        let mut b = begin(&data);
        b.file_len = 2000;
        let r = receive(&mut Stall(Cursor::new(data)), &b, &d.0, IDLE);
        assert_eq!(r, RecvOutcome::Failed("recv timeout"));
        assert!(!d.0.join("air").exists());
    }

    #[test]
    fn a_wrong_md5_fails_and_removes_the_file() {
        let d = dir();
        let data = vec![9u8; 500];
        let mut b = begin(&data);
        b.md5 = md5hex(b"other");
        assert_eq!(receive(&mut Cursor::new(data), &b, &d.0, IDLE), RecvOutcome::Failed("md5 verify_fail"));
        assert!(!d.0.join("air").exists());
    }

    #[test]
    fn the_md5_compares_without_regard_to_case() {
        let d = dir();
        let data = vec![3u8; 64];
        let mut b = begin(&data);
        b.md5 = b.md5.to_uppercase();
        assert!(matches!(receive(&mut Cursor::new(data), &b, &d.0, IDLE), RecvOutcome::Complete { .. }));
    }

    #[test]
    fn bytes_past_file_len_are_not_kept() {
        let d = dir();
        let data = vec![5u8; 300];
        let mut sent = data.clone();
        sent.extend(vec![0xffu8; 100]);
        let r = receive(&mut Cursor::new(sent), &begin(&data), &d.0, IDLE);
        assert!(matches!(r, RecvOutcome::Complete { .. }));
        assert_eq!(std::fs::read(d.0.join("air")).unwrap(), data);
    }

    #[test]
    fn an_existing_staging_file_is_never_overwritten() {
        let d = dir();
        std::fs::write(d.0.join("air"), b"mine").unwrap();
        let data = vec![1u8; 10];
        let r = receive(&mut Cursor::new(data.clone()), &begin(&data), &d.0, IDLE);
        assert_eq!(r, RecvOutcome::Failed("fail to create file"));
        assert_eq!(std::fs::read(d.0.join("air")).unwrap(), b"mine");
    }
}
