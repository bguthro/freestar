// SPDX-License-Identifier: GPL-3.0-or-later
//! A debug-only sink for the decrypted session: one JSON line per message, both directions, to a private file.
//! This is the one place in the front that writes request and reply bodies (the owner's site is in some of them), so it
//! runs only while a flag file exists, writes mode 0600 under a 0700 directory, and never goes to the log.
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

pub struct Recorder {
    file: Mutex<File>,
    path: PathBuf,
    start: Instant,
    on: AtomicBool,
}

impl Recorder {
    /// A recorder when `flag` exists and the file can be created in `dir`; otherwise None.
    pub fn open_if_enabled(flag: &Path, dir: &Path) -> Option<Recorder> {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        if !flag.exists() {
            return None;
        }
        let made = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir);
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let path = dir.join(format!("session-{secs}.jsonl"));
        let file = made.and_then(|_| std::fs::OpenOptions::new().create_new(true).append(true).mode(0o600).open(&path));
        match file {
            Ok(f) => Some(Recorder::from_file(f, path)),
            Err(_) => {
                crate::warn_once("record-open", "the session recording file cannot be created; recording is off");
                None
            }
        }
    }

    pub(crate) fn from_file(file: File, path: PathBuf) -> Recorder {
        Recorder { file: Mutex::new(file), path, start: Instant::now(), on: AtomicBool::new(true) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(test)]
    fn is_on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// Appends one record. A failed write turns the recorder off for good; relaying never depends on it.
    pub fn record(&self, client: u64, from_app: bool, line: &str) {
        if !self.on.load(Ordering::Relaxed) {
            return;
        }
        let m = serde_json::from_str::<serde_json::Value>(line).unwrap_or_else(|_| serde_json::Value::String(line.to_owned()));
        let rec = serde_json::json!({"t": self.start.elapsed().as_millis() as u64, "c": client, "d": if from_app { "app" } else { "imager" }, "m": m});
        let mut text = rec.to_string();
        text.push('\n');
        let mut f = self.file.lock().unwrap_or_else(|e| e.into_inner());
        if f.write_all(text.as_bytes()).is_err() {
            self.on.store(false, Ordering::Relaxed);
            crate::warn_once("record-write", "writing the session recording failed; recording is off");
        }
    }
}

#[cfg(test)]
#[path = "recorder_tests.rs"]
mod tests;
