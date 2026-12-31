// SPDX-License-Identifier: GPL-3.0-or-later
//! Saving a sub-frame to the album without ever filling the partition: a frame is skipped when the room left would drop under a
//! reserve, and a write that fails leaves no partial file behind (a truncated FITS looks like a frame and is not one).

use std::path::{Path, PathBuf};

/// Free space kept for the stack's own save and for stock, which share the partition.
pub const RESERVE: u64 = 64 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Saved {
    /// Written, under this name.
    Yes(PathBuf),
    NoRoom,
    Failed,
}

/// Bytes a normal user can still write under `dir`, or `None` when the system will not say.
pub fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` is a valid C string and `st` is a buffer of the right type; it is read only when the call returns 0.
    if unsafe { libc::statvfs(path.as_ptr(), st.as_mut_ptr()) } != 0 {
        return None;
    }
    let st = unsafe { st.assume_init() };
    // The field types are 32-bit on the unit (armv7) and 64-bit here, so the casts are needed there.
    #[allow(clippy::unnecessary_cast)]
    Some(st.f_bavail as u64 * st.f_frsize as u64)
}

/// Saves `bytes` as `Light_<target>_<exposure>s_<filter>_<when>[-k].fit` under `dir`; two frames in one second get a counter; a file is never overwritten.
pub fn save(dir: &Path, name_head: &str, when: &str, bytes: &[u8], free: &dyn Fn(&Path) -> Option<u64>) -> Saved {
    use std::io::Write;
    if free(dir).is_some_and(|f| f < bytes.len() as u64 + RESERVE) {
        return Saved::NoRoom;
    }
    for k in 0..100 {
        let tail = if k == 0 { String::new() } else { format!("-{k}") };
        let path = dir.join(format!("{name_head}_{when}{tail}.fit"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                if f.write_all(bytes).is_err() {
                    drop(f);
                    let _ = std::fs::remove_file(&path); // we created it just now: a partial file is not a frame
                    return Saved::Failed;
                }
                return Saved::Yes(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Saved::Failed,
        }
    }
    Saved::Failed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("freestar-subframe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into()).collect();
        v.sort();
        v
    }
    const PLENTY: &dyn Fn(&Path) -> Option<u64> = &|_| Some(10 << 30);

    #[test]
    fn a_frame_is_saved_when_there_is_room() {
        let d = scratch("room");
        assert!(matches!(save(&d, "Light_M42_2.0s_IRCUT", "20261213-010101", b"frame", PLENTY), Saved::Yes(_)));
        assert_eq!(names(&d), ["Light_M42_2.0s_IRCUT_20261213-010101.fit"]);
    }

    #[test]
    fn a_second_frame_in_the_same_second_gets_a_counter_and_nothing_is_overwritten() {
        let d = scratch("same");
        for _ in 0..3 {
            assert!(matches!(save(&d, "L", "t", b"x", PLENTY), Saved::Yes(_)));
        }
        assert_eq!(names(&d), ["L_t-1.fit", "L_t-2.fit", "L_t.fit"]);
    }

    #[test]
    fn a_frame_is_skipped_when_the_room_left_is_under_the_reserve() {
        let d = scratch("full");
        let low: &dyn Fn(&Path) -> Option<u64> = &|_| Some(RESERVE + 4); // 4 bytes over the reserve: a 5-byte frame does not fit
        assert_eq!(save(&d, "L", "t", b"frame", low), Saved::NoRoom);
        assert!(names(&d).is_empty());
    }

    #[test]
    fn a_frame_that_just_fits_is_saved() {
        let d = scratch("fits");
        let exact: &dyn Fn(&Path) -> Option<u64> = &|_| Some(RESERVE + 5);
        assert!(matches!(save(&d, "L", "t", b"frame", exact), Saved::Yes(_)));
    }

    #[test]
    fn an_unknown_free_size_does_not_stop_the_save() {
        let d = scratch("unknown");
        assert!(matches!(save(&d, "L", "t", b"frame", &|_| None), Saved::Yes(_)));
    }

    #[test]
    fn a_failed_write_is_reported_and_leaves_nothing_behind() {
        let d = scratch("fail").join("missing-dir");
        assert_eq!(save(&d, "L", "t", b"frame", PLENTY), Saved::Failed);
        assert!(!d.exists());
    }

    #[test]
    fn the_real_free_space_of_a_directory_is_known() {
        assert!(free_bytes(&std::env::temp_dir()).is_some_and(|n| n > 0));
        assert_eq!(free_bytes(Path::new("/definitely/not/here")), None);
    }
}
