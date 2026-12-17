//! Photos and thumbnails in the album, named as stock names them.

use super::colour::Picture;
use jpeg_encoder::{ColorType, Encoder};
use std::io::Write;
use std::path::Path;

pub const PHOTO_DIR: &str = "MyWorks/Scenery_photo";
pub const VIDEO_DIR: &str = "MyWorks/Scenery_video";
/// Free space kept for stock and the stacks, which share the partition.
pub const RESERVE: u64 = 64 * 1024 * 1024;
const THUMBNAIL: (u32, u32) = (296, 532);

/// Bytes free and percent used of the partition holding `dir`.
pub fn disk(dir: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` is a valid C string and `st` is a buffer of the right type; it is read only when the call returns 0.
    if unsafe { libc::statvfs(path.as_ptr(), st.as_mut_ptr()) } != 0 {
        return None;
    }
    let st = unsafe { st.assume_init() };
    // the field types are 32-bit on the unit and 64-bit here
    #[allow(clippy::unnecessary_cast)]
    let (free, all, size) = (st.f_bavail as u64, st.f_blocks as u64, st.f_frsize as u64);
    Some((free * size, 100 - (free * 100).checked_div(all).unwrap_or(0)))
}

/// `YYYY-MM-DD-HHMMSS`, the unit's local time.
pub fn stamp() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as libc::time_t;
    let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
    // SAFETY: `now` and `tm` live for the call, which fills `tm`; all zeroes is a valid `tm` if it does not.
    let tm = unsafe {
        libc::localtime_r(&now, tm.as_mut_ptr());
        tm.assume_init()
    };
    format!("{:04}-{:02}-{:02}-{:02}{:02}{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// The picture at `size` as a JPEG.
fn jpeg(picture: &Picture, size: (u32, u32)) -> Option<Vec<u8>> {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (luma, chroma) = picture.i420.split_at(w * h);
    let (u, v) = chroma.split_at(w * h / 4);
    let mut pixels = Vec::with_capacity((size.0 * size.1 * 3) as usize);
    for y in 0..size.1 as usize {
        let y = y * h / size.1 as usize;
        for x in 0..size.0 as usize {
            let x = x * w / size.0 as usize;
            let c = y / 2 * (w / 2) + x / 2;
            pixels.extend([luma[y * w + x], u[c], v[c]]);
        }
    }
    let mut out = Vec::new();
    Encoder::new(&mut out, 92).encode(&pixels, size.0 as u16, size.1 as u16, ColorType::Ycbcr).ok()?;
    Some(out)
}

/// A new file, never one that exists; removed again if it cannot be written whole.
fn create(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    let written = f.write_all(bytes);
    if written.is_err() {
        let _ = std::fs::remove_file(path);
    }
    written
}

/// A name under `dir` that is free: the stamp, with a counter if two come in one second.
pub fn free_name(album: &Path, dir: &str, stamp: &str, extension: &str) -> Option<String> {
    std::fs::create_dir_all(album.join(dir)).ok()?;
    (0..100).map(|k| if k == 0 { format!("{dir}/{stamp}-Scenery.{extension}") } else { format!("{dir}/{stamp}-{k}-Scenery.{extension}") }).find(|name| !album.join(name).exists())
}

/// The thumbnail that goes beside `name`.
pub fn thumbnail(album: &Path, name: &str, picture: &Picture) -> Option<()> {
    let stem = name.rsplit_once('.')?.0;
    create(&album.join(format!("{stem}_thn.jpg")), &jpeg(picture, THUMBNAIL)?).ok()
}

/// Saves the picture and its thumbnail; the name relative to the album.
/// Makes a photo slow, for the test that the stream does not wait for one.
#[cfg(test)]
pub(crate) static SAVE_DELAY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn save(album: &Path, picture: &Picture, stamp: &str) -> Option<String> {
    #[cfg(test)]
    std::thread::sleep(std::time::Duration::from_millis(SAVE_DELAY_MS.load(std::sync::atomic::Ordering::SeqCst)));
    let bytes = jpeg(picture, (picture.width, picture.height))?;
    let name = free_name(album, PHOTO_DIR, stamp, "jpg")?;
    if disk(album).is_some_and(|d| d.0 < RESERVE + bytes.len() as u64) {
        return None;
    }
    create(&album.join(&name), &bytes).ok()?;
    let _ = thumbnail(album, &name, picture);
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::colour::Picture;
    use std::path::PathBuf;

    fn grey(width: u32, height: u32) -> Picture {
        let n = (width * height) as usize;
        let mut i420 = vec![120; n];
        i420.resize(n * 3 / 2, 128);
        Picture { width, height, i420, ..Picture::default() }
    }

    fn album(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("freestar-photo-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// Width and height from a JPEG's start-of-frame segment.
    fn size(path: &Path) -> (u16, u16) {
        let d = std::fs::read(path).unwrap();
        assert_eq!(&d[..2], [0xff, 0xd8]);
        let at = d.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
        (u16::from_be_bytes([d[at + 7], d[at + 8]]), u16::from_be_bytes([d[at + 5], d[at + 6]]))
    }

    #[test]
    fn a_photo_is_a_jpeg_with_its_thumbnail_named_as_stock_does() {
        let a = album("one");
        let name = save(&a, &grey(64, 96), "2026-12-16-062826").unwrap();
        assert_eq!(name, "MyWorks/Scenery_photo/2026-12-16-062826-Scenery.jpg");
        assert_eq!(size(&a.join(&name)), (64, 96));
        assert_eq!(size(&a.join("MyWorks/Scenery_photo/2026-12-16-062826-Scenery_thn.jpg")), (296, 532));
    }

    #[test]
    fn a_second_photo_in_the_same_second_does_not_overwrite() {
        let a = album("two");
        let one = save(&a, &grey(16, 16), "2026-12-16-062826").unwrap();
        let two = save(&a, &grey(32, 32), "2026-12-16-062826").unwrap();
        assert_eq!(two, "MyWorks/Scenery_photo/2026-12-16-062826-1-Scenery.jpg");
        assert_eq!(size(&a.join(one)), (16, 16));
    }

    #[test]
    fn a_stamp_reads_as_date_and_time_of_day() {
        let s = stamp();
        assert_eq!(s.len(), 17, "{s}");
        assert!(s.chars().enumerate().all(|(i, c)| if [4, 7, 10].contains(&i) { c == '-' } else { c.is_ascii_digit() }), "{s}");
    }
}
