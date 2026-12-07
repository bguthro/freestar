// SPDX-License-Identifier: GPL-3.0-or-later
//! The image store (`/boot/Image`): name resolution confined to the root, byte ranges, thumbnails.
use std::fs::File;
use std::io::{self, Seek, SeekFrom};
use std::os::unix::io::AsRawFd;
use std::sync::atomic::{AtomicU32, Ordering};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub enum StoreError {
    /// The name resolves outside the store (or is malformed).
    Outside,
    /// Nothing is there.
    Missing,
}

const MAX_NAME: usize = 4096;

pub struct Store {
    /// The canonical root, for the confinement check.
    root: PathBuf,
    /// The root as it was given (`/boot/Image`), so an absolute name under it is recognised either way.
    given: PathBuf,
}

impl Store {
    pub fn new(root: PathBuf) -> Store {
        Store { root: std::fs::canonicalize(&root).unwrap_or_else(|_| root.clone()), given: root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a client's name to a path inside the store (files-and-album R8, but confined: stock does not
    /// confine). Accepted forms: root-relative, one leading `/`, or an absolute path under the root. Symlinks
    /// and `..` are resolved before the check, so nothing outside the root is ever returned.
    pub fn resolve(&self, name: &str) -> Result<PathBuf, StoreError> {
        if name.contains('\0') || name.len() > MAX_NAME {
            return Err(StoreError::Outside);
        }
        if name.is_empty() {
            return Err(StoreError::Missing);
        }
        let mut rel = name;
        let mut stripped = false;
        for prefix in [&self.root, &self.given] {
            if let Some(p) = prefix.to_str() {
                if let Some(rest) = name.strip_prefix(p) {
                    if rest.is_empty() || rest.starts_with('/') {
                        rel = rest.strip_prefix('/').unwrap_or(rest);
                        stripped = true;
                        break;
                    }
                }
            }
        }
        if !stripped {
            rel = name.strip_prefix('/').unwrap_or(name);
        }
        if rel.starts_with('/') {
            return Err(StoreError::Outside);
        }
        let canon = std::fs::canonicalize(self.root.join(rel)).map_err(|_| StoreError::Missing)?;
        if canon.starts_with(&self.root) {
            Ok(canon)
        } else {
            Err(StoreError::Outside)
        }
    }

    /// Open `path` read-only and return it positioned at `offset` (clamped to the length) with the number
    /// of bytes that remain. On Linux the opened file is checked to still be inside the root, which closes the
    /// gap between `resolve` and `open` (a symlink swapped in between).
    pub fn open_range(&self, path: &Path, offset: u64) -> io::Result<(File, u64)> {
        let mut f = File::open(path)?;
        let meta = f.metadata()?;
        if !meta.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file"));
        }
        if let Ok(real) = std::fs::read_link(format!("/proc/self/fd/{}", f.as_raw_fd())) {
            if !real.starts_with(&self.root) {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "outside the store"));
            }
        }
        let len = meta.len();
        let start = offset.min(len);
        f.seek(SeekFrom::Start(start))?;
        Ok((f, len - start))
    }

    /// The stored thumbnail of a file (`<base>_thn.jpg` beside it) or of a folder (`thn.jpg` inside it, else the
    /// newest `*_thn.jpg` inside it).
    pub fn thumbnail_for(&self, path: &Path) -> Option<PathBuf> {
        if path.is_dir() {
            let cover = path.join("thn.jpg");
            if cover.is_file() {
                return Some(cover);
            }
            return std::fs::read_dir(path)
                .ok()?
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().ends_with("_thn.jpg") && e.file_type().map(|t| t.is_file()).unwrap_or(false))
                .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
                .map(|e| e.path());
        }
        let t = Self::thumbnail_path(path);
        t.is_file().then_some(t)
    }

    /// The `<base>_thn.jpg` that belongs beside `file`.
    pub fn thumbnail_path(file: &Path) -> PathBuf {
        let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        file.with_file_name(format!("{stem}_thn.jpg"))
    }

    /// Write `jpeg` as the thumbnail of `file` if there is none: a dot-named temporary file in the same
    /// folder (no image extension, so no album listing picks it up), then a rename, so nobody ever reads half
    /// a file. Two writers racing both finish with the same complete file.
    pub fn write_thumbnail(&self, file: &Path, jpeg: &[u8]) -> io::Result<()> {
        static N: AtomicU32 = AtomicU32::new(0);
        let target = Self::thumbnail_path(file);
        if target.exists() {
            return Ok(());
        }
        let name = target.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let tmp = target.with_file_name(format!(".{name}.tmp{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let result = std::fs::write(&tmp, jpeg).and_then(|_| std::fs::rename(&tmp, &target));
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
