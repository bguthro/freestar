//! Test helpers: a self-deleting temporary directory.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!("image-filer-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&p).unwrap();
        TempDir(std::fs::canonicalize(&p).unwrap())
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
    pub fn write(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        p
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A 16-bit FITS file (`BZERO` 32768) of `w` by `h` whose raw sample at (x, y) is `f(x, y)`.
pub fn fits16(w: usize, h: usize, f: impl Fn(usize, usize) -> i16) -> Vec<u8> {
    let card = |k: &str, v: &str| -> Vec<u8> { format!("{k:<8}= {v:>20}").into_bytes().into_iter().chain(std::iter::repeat_n(b' ', 80)).take(80).collect() };
    let mut out = card("SIMPLE", "T");
    for (k, v) in [("BITPIX", "16"), ("NAXIS", "2"), ("NAXIS1", &w.to_string()), ("NAXIS2", &h.to_string()), ("BZERO", "32768")] {
        out.extend(card(k, v));
    }
    out.extend(format!("{:<80}", "END").bytes());
    while !out.len().is_multiple_of(2880) {
        out.push(b' ');
    }
    for y in 0..h {
        for x in 0..w {
            out.extend(f(x, y).to_be_bytes());
        }
    }
    while !out.len().is_multiple_of(2880) {
        out.push(0);
    }
    out
}

/// An uncompressed 8-bit AVI with one frame (`frame` is the raw DIB data).
pub fn avi8(width: i32, height: i32, frame: &[u8]) -> Vec<u8> {
    fn chunk(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut v = id.to_vec();
        v.extend((data.len() as u32).to_le_bytes());
        v.extend_from_slice(data);
        if data.len() % 2 == 1 {
            v.push(0);
        }
        v
    }
    fn list(kind: &[u8; 4], children: &[u8]) -> Vec<u8> {
        let mut body = kind.to_vec();
        body.extend_from_slice(children);
        chunk(b"LIST", &body)
    }
    let mut strf = Vec::new();
    strf.extend(40u32.to_le_bytes());
    strf.extend(width.to_le_bytes());
    strf.extend(height.to_le_bytes());
    strf.extend(1u16.to_le_bytes());
    strf.extend(8u16.to_le_bytes());
    strf.extend([0u8; 24]);
    let mut strh = b"vids".to_vec();
    strh.extend([0u8; 52]);
    let strl = list(b"strl", &[chunk(b"strh", &strh), chunk(b"strf", &strf)].concat());
    let hdrl = list(b"hdrl", &[chunk(b"avih", &[0u8; 56]), strl].concat());
    let movi = list(b"movi", &chunk(b"00db", frame));
    let mut body = b"AVI ".to_vec();
    body.extend(hdrl);
    body.extend(movi);
    let mut v = b"RIFF".to_vec();
    v.extend((body.len() as u32).to_le_bytes());
    v.extend(body);
    v
}
