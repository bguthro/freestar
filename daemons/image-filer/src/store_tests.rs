use super::*;
use crate::testutil::TempDir;
use std::io::{Read, Seek};

fn store() -> (TempDir, Store) {
    let d = TempDir::new();
    d.write("MyWorks/M31/a.fit", b"fits-bytes");
    d.write("MyWorks/M31/a_thn.jpg", b"thumb");
    d.write("top.txt", b"top");
    let s = Store::new(d.path().to_path_buf());
    (d, s)
}

#[test]
fn resolve_accepts_root_relative() {
    let (d, s) = store();
    assert_eq!(s.resolve("MyWorks/M31/a.fit").unwrap(), d.path().join("MyWorks/M31/a.fit"));
}

#[test]
fn resolve_accepts_one_leading_slash() {
    let (d, s) = store();
    assert_eq!(s.resolve("/MyWorks/M31/a.fit").unwrap(), d.path().join("MyWorks/M31/a.fit"));
    assert!(s.resolve("//MyWorks/M31/a.fit").is_err());
}

#[test]
fn resolve_accepts_absolute_under_root() {
    let (d, s) = store();
    let abs = format!("{}/MyWorks/M31/a.fit", d.path().display());
    assert_eq!(s.resolve(&abs).unwrap(), d.path().join("MyWorks/M31/a.fit"));
}

#[test]
fn resolve_bare_name_only_at_root() {
    let (d, s) = store();
    assert_eq!(s.resolve("top.txt").unwrap(), d.path().join("top.txt"));
    assert_eq!(s.resolve("a.fit"), Err(StoreError::Missing));
}

#[test]
fn resolve_inside_root_with_dotdot_that_stays_inside() {
    let (d, s) = store();
    assert_eq!(s.resolve("MyWorks/M31/../M31/a.fit").unwrap(), d.path().join("MyWorks/M31/a.fit"));
}

#[test]
fn resolve_rejects_dotdot_out_of_the_root() {
    let (_d, s) = store();
    // a file that exists outside (Outside) or not at all (Missing): either way it is refused
    let outside = TempDir::new();
    outside.write("secret.txt", b"secret");
    let up = format!("MyWorks/../../{}/secret.txt", outside.path().file_name().unwrap().to_string_lossy());
    assert_eq!(s.resolve(&up), Err(StoreError::Outside));
    assert!(s.resolve("MyWorks/../../../../etc/hostname").is_err());
    assert!(s.resolve("../x").is_err());
}

#[test]
fn resolve_rejects_absolute_outside_the_root() {
    let (_d, s) = store();
    // an absolute path outside the store is read as root-relative and so is simply missing
    assert!(s.resolve("/etc/hostname").is_err());
}

#[test]
fn resolve_rejects_symlink_out() {
    let (d, s) = store();
    let outside = TempDir::new();
    outside.write("secret.txt", b"secret");
    std::os::unix::fs::symlink(outside.path().join("secret.txt"), d.path().join("link.txt")).unwrap();
    std::os::unix::fs::symlink(outside.path(), d.path().join("linkdir")).unwrap();
    assert_eq!(s.resolve("link.txt"), Err(StoreError::Outside));
    assert_eq!(s.resolve("linkdir/secret.txt"), Err(StoreError::Outside));
}

#[test]
fn resolve_rejects_nul_empty_and_very_long_names() {
    let (_d, s) = store();
    assert_eq!(s.resolve("a\0b"), Err(StoreError::Outside));
    assert!(s.resolve("").is_err());
    assert!(s.resolve(&"a/".repeat(5000)).is_err());
}

#[test]
fn open_range_clamps_offset_past_end() {
    let (d, s) = store();
    let p = d.path().join("MyWorks/M31/a.fit");
    let (mut f, len) = s.open_range(&p, 0).unwrap();
    assert_eq!(len, 10);
    let mut b = String::new();
    f.read_to_string(&mut b).unwrap();
    assert_eq!(b, "fits-bytes");
    let (mut f, len) = s.open_range(&p, 4).unwrap();
    assert_eq!(len, 6);
    let mut b = String::new();
    f.read_to_string(&mut b).unwrap();
    assert_eq!(b, "-bytes");
    let (_f, len) = s.open_range(&p, 99).unwrap();
    assert_eq!(len, 0);
    let (mut f, _) = s.open_range(&p, 0).unwrap();
    assert_eq!(f.stream_position().unwrap(), 0);
}

#[test]
fn open_range_refuses_a_directory() {
    let (d, s) = store();
    assert!(s.open_range(&d.path().join("MyWorks"), 0).is_err());
}

#[test]
fn thumbnail_for_file_folder_and_none() {
    let (d, s) = store();
    assert_eq!(s.thumbnail_for(&d.path().join("MyWorks/M31/a.fit")), Some(d.path().join("MyWorks/M31/a_thn.jpg")));
    // a folder: the newest *_thn.jpg inside when there is no thn.jpg
    assert_eq!(s.thumbnail_for(&d.path().join("MyWorks/M31")), Some(d.path().join("MyWorks/M31/a_thn.jpg")));
    d.write("MyWorks/M31/thn.jpg", b"cover");
    assert_eq!(s.thumbnail_for(&d.path().join("MyWorks/M31")), Some(d.path().join("MyWorks/M31/thn.jpg")));
    assert_eq!(s.thumbnail_for(&d.path().join("top.txt")), None);
    assert_eq!(s.thumbnail_for(&d.path().join("MyWorks")), None);
}

#[test]
fn thumbnail_path_replaces_the_extension() {
    assert_eq!(Store::thumbnail_path(Path::new("/x/y/2026-Lunar.mp4")), PathBuf::from("/x/y/2026-Lunar_thn.jpg"));
    assert_eq!(Store::thumbnail_path(Path::new("/x/a.fit")), PathBuf::from("/x/a_thn.jpg"));
}

#[test]
fn write_thumbnail_is_atomic_and_idempotent() {
    let (d, s) = store();
    let fits = d.write("MyWorks/M42/b.fit", b"x");
    let target = d.path().join("MyWorks/M42/b_thn.jpg");
    let data = vec![7u8; 300_000];
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let t = target.clone();
    let st = stop.clone();
    let reader = std::thread::spawn(move || {
        let mut seen = 0u32;
        while !st.load(std::sync::atomic::Ordering::SeqCst) {
            if let Ok(b) = std::fs::read(&t) {
                assert_eq!(b.len(), 300_000, "a reader saw a partial thumbnail");
                seen += 1;
            }
        }
        seen
    });
    s.write_thumbnail(&fits, &data).unwrap();
    s.write_thumbnail(&fits, b"second call changes nothing").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    reader.join().unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), data);
    let leftovers: Vec<_> = std::fs::read_dir(d.path().join("MyWorks/M42")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(leftovers.len(), 2, "only the FITS and its thumbnail remain: {leftovers:?}");
}

/// The re-check after open uses /proc/self/fd, so it only exists on Linux (run in the Linux container at Task 6).
#[cfg(target_os = "linux")]
#[test]
fn open_range_refuses_a_path_outside_the_store_even_if_resolve_was_skipped() {
    let (_d, s) = store();
    let outside = TempDir::new();
    let p = outside.write("secret.txt", b"secret");
    let err = s.open_range(&p, 0).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
}
