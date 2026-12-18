//! Frames handed over in shared memory: the camera service writes each frame into a place (slot) of a file in tmpfs that its client has
//! mapped, and tells the client which place, instead of sending the 4 MB through the socket. A frame holds its place until it is dropped.

use crate::frame::{Words, SENSOR_HEIGHT, SENSOR_WIDTH};
use std::fs::OpenOptions;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Places in a ring: one frame being developed, one waiting for it, and two for the service to fill.
pub const SLOTS: usize = 4;
const WORDS: usize = (SENSOR_WIDTH * SENSOR_HEIGHT) as usize;

/// Where the frame files go: tmpfs where there is one.
pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("FREESTAR_SHM_DIR") {
        return PathBuf::from(d);
    }
    let shm = Path::new("/dev/shm");
    if shm.is_dir() {
        shm.to_path_buf()
    } else {
        std::env::temp_dir()
    }
}

#[cfg(target_os = "linux")]
fn reserve(file: &std::fs::File, len: usize) -> io::Result<()> {
    // SAFETY: a plain call on an open file.
    match unsafe { libc::posix_fallocate(file.as_raw_fd(), 0, len as libc::off_t) } {
        0 => Ok(()),
        e => Err(io::Error::from_raw_os_error(e)),
    }
}

/// The host the tests run on (macOS) has no `posix_fallocate`; its tmpfs-less temp files are not the case this guards.
#[cfg(not(target_os = "linux"))]
fn reserve(_: &std::fs::File, _: usize) -> io::Result<()> {
    Ok(())
}

/// Removes the frame files an earlier camera service left (it crashed or was killed before it could). Returns how many it removed. The
/// camera service calls this once at its start, before it makes any of its own.
pub fn remove_stale(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("freestar-frames-"))
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count()
}

struct Mapping {
    ptr: *mut u8,
    len: usize,
}

// SAFETY: the mapping is plain memory; who writes it and who reads it is arranged by the slot protocol, never by this type.
unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}

impl Mapping {
    fn new(file: &std::fs::File, len: usize, write: bool) -> io::Result<Mapping> {
        let prot = if write { libc::PROT_READ | libc::PROT_WRITE } else { libc::PROT_READ };
        // SAFETY: a shared mapping of `len` bytes of a file that is at least that long; the result is checked.
        let ptr = unsafe { libc::mmap(std::ptr::null_mut(), len, prot, libc::MAP_SHARED, file.as_raw_fd(), 0) };
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Mapping { ptr: ptr.cast(), len })
    }

    fn slot(&self, index: usize) -> &[u16] {
        assert!(index < SLOTS);
        // SAFETY: inside the mapping, 2-byte aligned (slots are whole frames from a page-aligned base).
        unsafe { std::slice::from_raw_parts(self.ptr.cast::<u16>().add(index * WORDS), WORDS) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: the pointer and length are the ones mmap gave.
        unsafe { libc::munmap(self.ptr.cast(), self.len) };
    }
}

/// The service's end: the file, mapped for writing. The file is removed when this is dropped.
pub struct Ring {
    map: Mapping,
    path: PathBuf,
}

impl Ring {
    pub fn create(dir: &Path) -> io::Result<Ring> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let path = dir.join(format!("freestar-frames-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        let file = OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path)?;
        let len = SLOTS * WORDS * 2;
        // The pages are reserved now: a sparse file would fault (SIGBUS) in the middle of a frame when memory ran short.
        let made = file.set_len(len as u64).and_then(|()| reserve(&file, len)).and_then(|()| Mapping::new(&file, len, true));
        match made {
            Ok(map) => Ok(Ring { map, path }),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(e)
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The place to write frame `index` into. The caller owns the place (it is free) while it writes.
    pub fn slot_mut(&mut self, index: usize) -> &mut [u16] {
        assert!(index < SLOTS);
        // SAFETY: as `Mapping::slot`, and `&mut self` makes this the only reference made through this end.
        unsafe { std::slice::from_raw_parts_mut(self.map.ptr.cast::<u16>().add(index * WORDS), WORDS) }
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The client's end: the same file, mapped for reading.
#[derive(Clone)]
pub struct View {
    map: Arc<Mapping>,
}

impl View {
    pub fn open(path: &Path) -> io::Result<View> {
        let file = OpenOptions::new().read(true).open(path)?;
        let len = SLOTS * WORDS * 2;
        if file.metadata()?.len() < len as u64 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "frame file too short"));
        }
        Ok(View { map: Arc::new(Mapping::new(&file, len, false)?) })
    }

    /// A frame in place `index`. `give_back` is called with the index when the frame is dropped.
    pub fn frame(&self, index: usize, give_back: impl Fn(usize) + Send + Sync + 'static) -> Option<Slot> {
        (index < SLOTS).then(|| Slot { map: self.map.clone(), index, give_back: Box::new(give_back) })
    }
}

/// One frame, read in place; its place goes back to the service when this is dropped.
pub struct Slot {
    map: Arc<Mapping>,
    index: usize,
    give_back: Box<dyn Fn(usize) + Send + Sync>,
}

impl Words for Slot {
    fn words(&self) -> &[u16] {
        self.map.slot(self.index)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        (self.give_back)(self.index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_ring_writes_the_view_reads_and_dropping_a_frame_gives_its_place_back() {
        let mut ring = Ring::create(&std::env::temp_dir()).unwrap();
        let path = ring.path().to_path_buf();
        assert!(path.exists());
        ring.slot_mut(0).fill(11);
        ring.slot_mut(3).fill(33);
        let view = View::open(&path).unwrap();
        let given = Arc::new(std::sync::Mutex::new(Vec::new()));
        let g = given.clone();
        let a = view.frame(3, move |i| g.lock().unwrap().push(i)).unwrap();
        let g = given.clone();
        let b = view.frame(0, move |i| g.lock().unwrap().push(i)).unwrap();
        assert!(a.words().iter().all(|&v| v == 33) && b.words().iter().all(|&v| v == 11));
        assert_eq!((a.words().len(), SLOTS), (WORDS, 4));
        assert!(view.frame(SLOTS, |_| {}).is_none(), "no such place");
        drop(a);
        assert_eq!(*given.lock().unwrap(), [3]);
        // a write after the view was made shows through it (it is the same memory)
        ring.slot_mut(0).fill(12);
        assert!(b.words().iter().all(|&v| v == 12));
        drop(b);
        assert_eq!(*given.lock().unwrap(), [3, 0]);
        drop(ring);
        assert!(!path.exists(), "the file goes with the ring");
        // the view still reads what it had mapped
        assert_eq!(view.map.slot(3)[0], 33);
    }

    #[test]
    fn the_sweep_removes_old_frame_files_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("freestar-shm-sweep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        for name in ["freestar-frames-1-0", "freestar-frames-99-7", "other-file", "freestar-frames"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        assert_eq!(remove_stale(&dir), 2);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["freestar-frames", "other-file"]);
        assert_eq!(remove_stale(Path::new("/nonexistent/freestar-no-such-dir")), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_ring_cannot_be_made_where_there_is_no_directory() {
        assert!(Ring::create(Path::new("/nonexistent/freestar-no-such-dir")).is_err());
    }
}
