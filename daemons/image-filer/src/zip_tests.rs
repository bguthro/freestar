use super::*;
use crate::testutil::TempDir;
use std::process::Command;

/// Read an archive with Python's zipfile (an independent reader); None when python3 is not installed.
fn read_back(bytes: &[u8]) -> Option<Vec<(String, u64, String)>> {
    let d = TempDir::new();
    let p = d.path().join("a.zip");
    std::fs::write(&p, bytes).unwrap();
    let script = "import zipfile,sys,json,hashlib\nz=zipfile.ZipFile(sys.argv[1])\nassert z.testzip() is None\nprint(json.dumps([[i.filename,i.file_size,hashlib.sha256(z.read(i)).hexdigest()] for i in z.infolist()]))";
    let out = Command::new("python3").args(["-I", "-c", script]).arg(&p).output().ok()?;
    assert!(out.status.success(), "python zipfile rejected the archive: {}", String::from_utf8_lossy(&out.stderr));
    let v: Vec<(String, u64, String)> = serde_json::from_slice(&out.stdout).unwrap();
    Some(v)
}

fn sha(b: &[u8]) -> String {
    let out = Command::new("python3")
        .args(["-I", "-c", "import hashlib,sys;print(hashlib.sha256(sys.stdin.buffer.read()).hexdigest())"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            use std::io::Write;
            c.stdin.take().unwrap().write_all(b)?;
            c.wait_with_output()
        })
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn crc32_known_vector() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32(b""), 0);
}

#[test]
fn zip_roundtrips_in_an_independent_reader() {
    let big: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let z = build(&[("tmp/zwo/log/a.txt", b"hello hello hello hello"), ("b.bin", &big), ("empty", b"")]);
    let Some(entries) = read_back(&z) else {
        eprintln!("python3 missing: skipped");
        return;
    };
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].0, "tmp/zwo/log/a.txt");
    assert_eq!(entries[0].1, 23);
    assert_eq!(entries[1].1, 200_000);
    assert_eq!(entries[1].2, sha(&big));
    assert_eq!(entries[2].1, 0);
}

#[test]
fn zip_crc_and_sizes_are_checked_by_the_reader() {
    // testzip() inside read_back verifies every CRC; incompressible data goes through the stored path
    let noise: Vec<u8> = (0..5000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let z = build(&[("noise", &noise)]);
    if let Some(entries) = read_back(&z) {
        assert_eq!(entries[0].1, 5000);
        assert_eq!(entries[0].2, sha(&noise));
    }
}

#[test]
fn archive_is_deterministic() {
    assert_eq!(build(&[("a", b"xyz")]), build(&[("a", b"xyz")]));
}

#[test]
fn single_entry_is_a_valid_zip_that_starts_with_pk() {
    let z = build(&[("2026-02-28-222632-Lunar_thn.jpg", &[0xff, 0xd8, 0xff, 0xd9])]);
    assert_eq!(&z[..4], b"PK\x03\x04");
    assert_eq!(&z[z.len() - 22..z.len() - 18], b"PK\x05\x06");
}
