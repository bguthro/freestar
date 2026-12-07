// SPDX-License-Identifier: GPL-3.0-or-later
//! The one setting: whether the daemon may write `_thn.jpg` files (`/home/pi/freestar/image-filer.json`).
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ThumbPolicy {
    Write,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    pub thumbnails: ThumbPolicy,
}

/// Read the config now. A missing file is the default (`Write`, like stock); an unreadable file, bad JSON or an
/// invalid value is also `Write`, with one log line per process.
pub fn read(path: &Path) -> Config {
    let default = Config { thumbnails: ThumbPolicy::Write };
    let Ok(text) = std::fs::read_to_string(path) else {
        return default;
    };
    let value = serde_json::from_str::<serde_json::Value>(&text).ok();
    match value.as_ref().and_then(|v| v.get("thumbnails")).and_then(|t| t.as_str()) {
        Some("write") => default,
        Some("never") => Config { thumbnails: ThumbPolicy::Never },
        _ => {
            crate::warn_once("config", "image-filer.json has no valid \"thumbnails\" value (write or never); using write");
            default
        }
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
