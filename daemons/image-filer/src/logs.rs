// SPDX-License-Identifier: GPL-3.0-or-later
//! The two log bundles. Sources are listed here and nowhere else: never Wi-Fi configs, `hostapd.conf`, the
//! licence or the settings XML (design §5.4).
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

pub trait Sources {
    /// Kernel messages (the last 5000 lines).
    fn kernel(&self) -> Option<Vec<u8>>;
    /// The last 5000 journal lines of a unit.
    fn unit(&self, unit: &str) -> Option<Vec<u8>>;
    /// The stock world's own `log_*.txt` files: (file name, contents).
    fn zwo_logs(&self) -> Vec<(String, Vec<u8>)>;
}

const LOG_PREFIX: &str = "tmp/zwo/log/";
const MAX_FILE: u64 = 2 * 1024 * 1024;
const MAX_JOURNAL: usize = 8 * 1024 * 1024;

/// The `get_server_log` entries: (path in the zip, bytes), named as stock names them. An unreadable source is
/// left out.
pub fn collect(src: &dyn Sources) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    if let Some(b) = src.kernel() {
        out.push((format!("{LOG_PREFIX}dmesg.txt"), b));
    }
    if let Some(b) = src.unit("dhcpcd.service") {
        out.push((format!("{LOG_PREFIX}dhcpcd.txt"), b));
    }
    if let Some(b) = src.unit("dnsmasq.service") {
        out.push((format!("{LOG_PREFIX}dnsmasq.txt"), b));
    }
    for (name, b) in src.zwo_logs() {
        out.push((format!("{LOG_PREFIX}{name}"), b));
    }
    out
}

fn read_capped(path: &Path) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    File::open(path).ok()?.take(MAX_FILE).read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// Regular files in `dir` whose names start with `prefix` and end with `.txt`, sorted by name.
fn matching(dir: &Path, prefix: &str) -> Vec<(String, Vec<u8>)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(String, Vec<u8>)> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(prefix) && name.ends_with(".txt") {
                read_capped(&e.path()).map(|b| (name, b))
            } else {
                None
            }
        })
        .collect();
    out.sort();
    out
}

/// `Autorun_Log*.txt` under `<root>/log`, sorted by name.
pub fn autorun(root: &Path) -> Vec<(String, Vec<u8>)> {
    matching(&root.join("log"), "Autorun_Log")
}

/// The real sources on the unit: `journalctl` (no shell) and the files in `zwo_log_dir`.
pub struct Journal {
    pub zwo_log_dir: PathBuf,
}

fn journalctl(key: &str, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("journalctl").args(args).arg("--no-pager").output().ok();
    match out {
        Some(o) if o.status.success() && !o.stdout.is_empty() && !String::from_utf8_lossy(&o.stdout[..o.stdout.len().min(200)]).contains("No journal files were opened") => {
            let mut b = o.stdout;
            b.truncate(MAX_JOURNAL);
            Some(b)
        }
        _ => {
            crate::warn_once(key, &format!("log source {key} is not readable; leaving it out of the bundle"));
            None
        }
    }
}

impl Sources for Journal {
    fn kernel(&self) -> Option<Vec<u8>> {
        journalctl("kernel", &["-k", "-n", "5000"])
    }
    fn unit(&self, unit: &str) -> Option<Vec<u8>> {
        journalctl(unit, &["-u", unit, "-n", "5000"])
    }
    fn zwo_logs(&self) -> Vec<(String, Vec<u8>)> {
        matching(&self.zwo_log_dir, "log_")
    }
}

#[cfg(test)]
#[path = "logs_tests.rs"]
mod tests;
