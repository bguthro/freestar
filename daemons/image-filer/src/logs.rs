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
    let zwo = src.zwo_logs();
    let mut learned = licence_values(&zwo);
    learned.extend(credential_values(&zwo));
    learned.sort_by_key(|v| std::cmp::Reverse(v.len()));
    learned.dedup();
    for (name, b) in zwo {
        out.push((format!("{LOG_PREFIX}{name}"), redact_licence(&b, &learned)));
    }
    out
}

/// Keys whose values on a licence line are secrets: the serial and the three authorisation strings.
const LICENCE_KEYS: [&str; 5] = ["sn:", "cpuId:", "auth_code:", "digest:", "sign:"];
const REDACTED: &str = "<redacted>";

fn is_licence_line(text: &str) -> bool {
    text.to_ascii_lowercase().contains("licen") || text.contains("auth_code:")
}

/// The key at the start of `rest`, when it begins a word.
fn key_at(rest: &str, before: Option<char>) -> Option<&'static str> {
    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    LICENCE_KEYS.into_iter().find(|k| rest.starts_with(k))
}

/// A value runs to the next comma, space or end of line.
fn value_len(after_key: &str) -> usize {
    after_key.find([',', ' ', '\r', '\n']).unwrap_or(after_key.len())
}

/// The secret values (6 characters or more) that licence lines of the stock logs carry, longest first.
fn licence_values(files: &[(String, Vec<u8>)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, bytes) in files {
        for line in String::from_utf8_lossy(bytes).lines().filter(|l| is_licence_line(l)) {
            let mut before = None;
            let mut rest = line;
            while let Some(c) = rest.chars().next() {
                if let Some(key) = key_at(rest, before) {
                    let after = &rest[key.len()..];
                    let n = value_len(after);
                    if n >= 6 && !out.iter().any(|v| v == &after[..n]) {
                        out.push(after[..n].to_owned());
                    }
                    before = Some(':');
                    rest = &after[n..];
                } else {
                    before = Some(c);
                    rest = &rest[c.len_utf8()..];
                }
            }
        }
    }
    out.sort_by_key(|v| std::cmp::Reverse(v.len()));
    out
}

/// What the stock imager's licence check writes, redacted three ways so a secret does not survive in any of them:
/// the value after each key on a licence line (`[ParsePlusLicense]sn:..., auth_code:..., digest:..., sign:...`);
/// the shell lines of that check (the output labelled `sign_ba...` and `dgst_st...`, and the quoted string of the
/// `openssl dgst` command, which is the serial and `auth_code` joined); and every occurrence of a value learned from
/// a licence line (`learned`). The bundle is uploaded by the app. Every other line is kept byte for byte.
fn redact_licence(bytes: &[u8], learned: &[String]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        let mut text = String::from_utf8_lossy(line).into_owned();
        if text.contains("popen output(sign_ba") || text.contains("popen output(dgst_st") {
            if let Some(at) = text.find("ms):") {
                let (head, value) = text.split_at(at + 4);
                let eol = if value.ends_with('\n') { "\n" } else { "" };
                if !value.trim().is_empty() {
                    text = format!("{head}{REDACTED}{eol}");
                }
            }
        }
        if text.contains("dgst_str_fn=") {
            if let Some(start) = text.find("echo -n \"") {
                let from = start + "echo -n \"".len();
                if let Some(len) = text[from..].find('"') {
                    text.replace_range(from..from + len, REDACTED);
                }
            }
        }
        if is_licence_line(&text) {
            let mut redacted = String::new();
            let mut rest: &str = &text;
            while let Some(c) = rest.chars().next() {
                if let Some(key) = key_at(rest, redacted.chars().last()) {
                    redacted.push_str(key);
                    redacted.push_str(REDACTED);
                    let after = &rest[key.len()..];
                    rest = &after[value_len(after)..];
                } else {
                    redacted.push(c);
                    rest = &rest[c.len_utf8()..];
                }
            }
            text = redacted;
        }
        text = redact_credentials(&text);
        for v in learned {
            text = text.replace(v.as_str(), REDACTED);
        }
        out.extend_from_slice(text.as_bytes());
    }
    out
}

/// Names whose value is a credential, longest first (`wpa_passphrase` before `passphrase`).
const CREDENTIAL_NAMES: [&str; 6] = ["wpa_passphrase", "sae_password", "passphrase", "password", "passwd", "psk"];

/// Byte ranges in `text` that hold a credential: the value of a line that starts `key=` (the access point's
/// passphrase in a config dump), of `name=value`, `name = "value"` and JSON `"name": "value"` for each of
/// [`CREDENTIAL_NAMES`], and the inside of a `"key_envelope":{...}` object (encrypted key material the stock
/// imager sends the app). Empty values are not credentials. Ranges do not overlap.
fn credential_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let lead = text.len() - text.trim_start().len();
    if text[lead..].starts_with("key=") {
        let start = lead + 4;
        let end = text[start..].find(['\r', '\n']).map_or(text.len(), |n| start + n);
        if end > start {
            spans.push((start, end));
        }
    }
    for name in CREDENTIAL_NAMES {
        for (at, _) in text.match_indices(name) {
            if text[..at].chars().last().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let mut i = at + name.len();
            let rest = |i: usize| &text[i..];
            if rest(i).starts_with('"') {
                i += 1; // the closing quote of a JSON key
            }
            i += rest(i).len() - rest(i).trim_start_matches([' ', '\t']).len();
            if !(rest(i).starts_with('=') || rest(i).starts_with(':')) {
                continue;
            }
            i += 1;
            i += rest(i).len() - rest(i).trim_start_matches([' ', '\t']).len();
            let (start, end) = if rest(i).starts_with('"') {
                let inner = i + 1;
                (inner, text[inner..].find('"').map_or(text.len(), |n| inner + n))
            } else {
                (i, text[i..].find(|c: char| c.is_whitespace() || matches!(c, ',' | '}' | ';' | '"')).map_or(text.len(), |n| i + n))
            };
            if end > start {
                spans.push((start, end));
            }
        }
    }
    if let Some(at) = text.find("\"key_envelope\"") {
        if let Some(open) = text[at..].find('{').map(|n| at + n + 1) {
            if let Some(close) = text[open..].find('}').map(|n| open + n) {
                if close > open {
                    spans.push((open, close));
                }
            }
        }
    }
    spans.sort_unstable();
    spans.dedup();
    // keep the first of any overlapping pair
    let mut out: Vec<(usize, usize)> = Vec::new();
    for s in spans {
        if out.last().is_none_or(|l| s.0 >= l.1) {
            out.push(s);
        }
    }
    out
}

fn redact_credentials(text: &str) -> String {
    let mut out = text.to_owned();
    for (s, e) in credential_spans(text).into_iter().rev() {
        out.replace_range(s..e, REDACTED);
    }
    out
}

/// Credential values (6 characters or more) found in the stock logs, so the same value is removed wherever else
/// it turns up. Values of `key_envelope` objects are not learned (they are long, and one object is replaced whole).
fn credential_values(files: &[(String, Vec<u8>)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, bytes) in files {
        let text = String::from_utf8_lossy(bytes);
        for line in text.lines() {
            for (s, e) in credential_spans(line) {
                let v = &line[s..e];
                if v.len() >= 6 && !line[..s].ends_with('{') && !out.iter().any(|x| x == v) {
                    out.push(v.to_owned());
                }
            }
        }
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
