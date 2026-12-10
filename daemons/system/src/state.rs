// SPDX-License-Identifier: GPL-3.0-or-later
//! `/home/pi/freestar/system.json`: the values Freestar keeps, one JSON object of named values. A write-through
//! method's values sit under the method's name (`"set_setting": {"lang": ...}`); they are re-read from stock at
//! every start (`seed`), so stock wins over the file while it runs. Saved atomically: a temp file in the same folder,
//! mode 0600, fsync, rename, fsync of the folder. A missing or unreadable file is an empty state, never a reason to stop.
use serde_json::{Map, Value};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct State {
    path: PathBuf,
    values: Map<String, Value>,
}

/// The temp file a save writes before renaming it over `path`: `.<name>.tmp` beside it.
pub fn temp_path(path: &Path) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "state".into());
    path.with_file_name(format!(".{name}.tmp"))
}

impl State {
    pub fn load(path: &Path) -> State {
        let mut values = Map::new();
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(Value::Object(m)) => values = m,
                _ => crate::warn_once("state", &format!("{} is not a JSON object; starting from an empty state", path.display())),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => crate::warn_once("state", &format!("cannot read {} ({e}); starting from an empty state", path.display())),
        }
        State { path: path.to_owned(), values }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.values.insert(key.to_owned(), value);
    }

    pub fn save(&self) -> io::Result<()> {
        let tmp = self.write_temp()?;
        std::fs::rename(&tmp, &self.path)?;
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            // the rename is durable once the folder is synced; best effort where a folder cannot be opened
            if let Ok(d) = std::fs::File::open(dir) {
                let _ = d.sync_all();
            }
        }
        Ok(())
    }

    /// The first half of `save`: the new contents in the temp file, mode 0600, synced. The live file is untouched.
    pub(crate) fn write_temp(&self) -> io::Result<PathBuf> {
        let tmp = temp_path(&self.path);
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        // a leftover from a crash may have another owner's mode; start fresh
        match std::fs::remove_file(&tmp) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        let text = serde_json::to_string_pretty(&Value::Object(self.values.clone())).map_err(io::Error::other)?;
        f.write_all(text.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        Ok(tmp)
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
