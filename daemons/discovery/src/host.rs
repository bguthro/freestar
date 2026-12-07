// SPDX-License-Identifier: GPL-3.0-or-later
//! Where each reply field comes from on the host (design §6). Every source is read per request, as
//! the unprivileged `pi` user; a source that cannot be read leaves its field out (one log line
//! saying which file and why, never any contents). Nothing here writes anything (R20a).

use crate::models::Models;
use crate::protocol::Fields;
use md5::{Digest, Md5};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Reads at most this much of any file; every source is small.
const READ_CAP: u64 = 1 << 20;
/// Longest string taken from a file into the reply.
const MAX_STRING: usize = 128;
/// The control server whose clients are counted.
pub const CONTROL_PORT: u16 = 4700;

pub trait Sources {
    fn read_fields(&self) -> Fields;
}

#[derive(Debug, Clone)]
pub struct Paths {
    pub license: PathBuf,
    pub ap_conf: PathBuf,
    pub bssid: PathBuf,
    pub settings_xml: PathBuf,
    pub tcp: PathBuf,
    pub tcp6: PathBuf,
    pub device_tree: PathBuf,
    pub models: PathBuf,
}

impl Default for Paths {
    fn default() -> Paths {
        Paths {
            license: "/home/pi/.ZWO/zwoair_license".into(),
            ap_conf: "/home/pi/wlan0.conf".into(),
            bssid: "/sys/class/net/uap0/address".into(),
            settings_xml: "/home/pi/.ZWO/ASIAIR_imager.xml".into(),
            tcp: "/proc/net/tcp".into(),
            tcp6: "/proc/net/tcp6".into(),
            device_tree: "/proc/device-tree/model".into(),
            models: "/usr/lib/freestar/models.json".into(),
        }
    }
}

pub struct HostSources {
    pub paths: Paths,
    log: Box<dyn Fn(&str) + Send + Sync>,
    /// Omissions already reported; a field is reported again only after it has come back.
    warned: Mutex<BTreeSet<&'static str>>,
}

impl HostSources {
    pub fn new(paths: Paths) -> HostSources {
        HostSources::with_logger(paths, Box::new(|m| eprintln!("freestar-discovery: {m}")))
    }

    pub fn with_logger(paths: Paths, log: Box<dyn Fn(&str) + Send + Sync>) -> HostSources {
        HostSources { paths, log, warned: Mutex::new(BTreeSet::new()) }
    }

    /// Log "omitting <field>: <why>" once per outage of that field.
    fn note<T>(&self, field: &'static str, r: &Result<T, String>) {
        let mut w = self.warned.lock().unwrap_or_else(|e| e.into_inner());
        match r {
            Ok(_) => {
                w.remove(field);
            }
            Err(why) => {
                if w.insert(field) {
                    (self.log)(&format!("omitting {field}: {why}"));
                }
            }
        }
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>, String> {
        let mut buf = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(READ_CAP).read_to_end(&mut buf))
            .map_err(|e| format!("{}: {}", path.display(), e.kind()))?;
        Ok(buf)
    }

    fn read_text(&self, path: &Path) -> Result<String, String> {
        String::from_utf8(self.read(path)?).map_err(|_| format!("{}: not UTF-8", path.display()))
    }
}

impl Sources for HostSources {
    fn read_fields(&self) -> Fields {
        let mut f = Fields::default();

        // Model identity: the device-tree string looked up in the models table (data, not code).
        let model = self.read_text(&self.paths.device_tree).and_then(|board| {
            let table = Models::parse(&self.read_text(&self.paths.models)?)
                .map_err(|e| format!("{}: {e}", self.paths.models.display()))?;
            table
                .lookup(&board)
                .cloned()
                .ok_or_else(|| "no models-table row matches this board".to_string())
        });
        self.note("product_model and model flags", &model);
        if let Ok(m) = model {
            f.product_model = m.product_model;
            f.can_star_mode_sel_cam = m.can_star_mode_sel_cam;
            f.custom_model = m.custom_model;
        }

        // sn, from the licence file.
        let sn = self.read(&self.paths.license).and_then(|b| {
            parse_license_sn(&b).ok_or_else(|| format!("{}: no usable sn", self.paths.license.display()))
        });
        self.note("sn", &sn);
        f.sn = sn.ok();

        // ssid and serc: only those two lines of the AP configuration are ever kept.
        let ap = self.read_text(&self.paths.ap_conf).map(|t| parse_hostapd_lines(&t));
        self.note("ssid and serc", &ap);
        if let Ok((ssid, serc)) = ap {
            f.ssid = ssid;
            f.serc = serc;
        }

        // is_verified is always sent: a presence check of the licence (not cryptographic), also
        // requiring the AP name, when known, to carry the same sn.
        f.is_verified = match (&f.sn, &f.ssid) {
            (Some(sn), Some(ssid)) => ssid.ends_with(sn.as_str()),
            (Some(_), None) => true,
            (None, _) => false,
        };

        let mac = self
            .read_text(&self.paths.bssid)
            .and_then(|t| parse_mac(&t).ok_or_else(|| format!("{}: not a MAC address", self.paths.bssid.display())));
        self.note("bssid", &mac);
        f.bssid = mac.ok();

        // The lock. An absent element is the default (off); an unreadable file is unknown.
        let lock = self.read_text(&self.paths.settings_xml).and_then(|x| {
            let (en, pw) = lock_fields(&xml_lock(&x));
            if en.is_none() {
                Err("connection lock enabled but no usable password stored".to_string())
            } else {
                Ok((en, pw))
            }
        });
        self.note("connect_lock and password", &lock);
        if let Ok((en, pw)) = lock {
            f.connect_lock = en;
            f.password = pw;
        }

        // Clients connected to the control server, localhost excluded (session-handshake R3, R4).
        let clients = self.read_text(&self.paths.tcp).map(|t4| {
            let t6 = self.read_text(&self.paths.tcp6).unwrap_or_default();
            count_clients(&t4, &t6, CONTROL_PORT, &localhost_addresses())
        });
        self.note("tcp_client_num", &clients);
        f.tcp_client_num = clients.ok();
        f
    }
}

/// The first address `localhost` resolves to: connections from it are internal, not clients.
fn localhost_addresses() -> Vec<IpAddr> {
    match ("localhost", 0).to_socket_addrs() {
        Ok(mut it) => it.next().map(|a| vec![normalise(a.ip())]).unwrap_or_default(),
        Err(_) => vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
    }
}

fn normalise(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(v6)),
        v4 => v4,
    }
}

pub fn parse_license_sn(bytes: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let sn = v.get("sn")?.as_str()?;
    (!sn.is_empty() && sn.len() <= MAX_STRING).then(|| sn.to_string())
}

/// `(ssid, wpa_key_mgmt)`: the first `ssid=` and `wpa_key_mgmt=` lines, nothing else retained
/// (the file also holds the Wi-Fi passphrase).
pub fn parse_hostapd_lines(text: &str) -> (Option<String>, Option<String>) {
    let (mut ssid, mut serc) = (None, None);
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if ssid.is_none() {
            if let Some(v) = line.strip_prefix("ssid=") {
                ssid = Some(v).filter(|v| !v.is_empty() && v.len() <= MAX_STRING).map(str::to_string);
            }
        }
        if serc.is_none() {
            if let Some(v) = line.strip_prefix("wpa_key_mgmt=") {
                serc = Some(v).filter(|v| !v.is_empty() && v.len() <= MAX_STRING).map(str::to_string);
            }
        }
    }
    (ssid, serc)
}

/// A MAC address as 17 lowercase characters, `aa:bb:cc:dd:ee:ff`.
pub fn parse_mac(text: &str) -> Option<String> {
    let t = text.trim().to_ascii_lowercase();
    let ok = t.len() == 17
        && t.split(':').count() == 6
        && t.split(':').all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()));
    ok.then_some(t)
}

#[derive(Debug, Default, PartialEq)]
pub struct LockSetting {
    /// The `is_enable` element is present (whatever its text).
    pub present: bool,
    pub enabled: Option<bool>,
    pub password: Option<String>,
}

/// Read `setting2/imager/connect_lock/{is_enable,password}` from the settings XML: a small tag
/// scanner for that one path (first occurrence of each element wins).
pub fn xml_lock(xml: &str) -> LockSetting {
    let mut out = LockSetting::default();
    let mut stack: Vec<&str> = Vec::new();
    let mut rest = xml;
    let mut seen_enable = false;
    let mut seen_pw = false;
    while let Some(lt) = rest.find('<') {
        // Text before this tag belongs to the element on top of the stack.
        let text = &rest[..lt];
        rest = &rest[lt..];
        let target = stack.as_slice();
        if target == ["setting2", "imager", "connect_lock", "is_enable"] && !seen_enable {
            seen_enable = true;
            out.present = true;
            out.enabled = match text.trim().to_ascii_lowercase().as_str() {
                "true" | "1" => Some(true),
                "false" | "0" => Some(false),
                _ => None,
            };
        } else if target == ["setting2", "imager", "connect_lock", "password"] && !seen_pw {
            seen_pw = true;
            let p = unescape(text.trim());
            out.password = (!p.is_empty() && p.len() <= MAX_STRING).then_some(p);
        }
        if rest.starts_with("<!--") {
            match rest.find("-->") {
                Some(e) => rest = &rest[e + 3..],
                None => break,
            }
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[1..gt];
        rest = &rest[gt + 1..];
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(close) = tag.strip_prefix('/') {
            if stack.last().copied() == Some(close.trim()) {
                stack.pop();
            }
        } else if !tag.ends_with('/') {
            let name = tag.split(|c: char| c.is_whitespace()).next().unwrap_or("");
            stack.push(name);
        }
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// `(connect_lock, password)` for the reply. Lock off or absent: false and no password. Lock on
/// with a stored password: true and its MD5 as lowercase hex. Lock on without one, or an
/// unreadable `is_enable`: unknown, so both are left out.
pub fn lock_fields(l: &LockSetting) -> (Option<bool>, Option<String>) {
    match (l.present, l.enabled, &l.password) {
        (false, _, _) => (Some(false), None),
        (true, Some(false), _) => (Some(false), None),
        (true, Some(true), Some(p)) => (Some(true), Some(format!("{:x}", Md5::digest(p.as_bytes())))),
        _ => (None, None),
    }
}

/// Distinct remote addresses with an ESTABLISHED socket on `local_port`, `internal` excluded.
/// Takes the text of `/proc/net/tcp` and `/proc/net/tcp6`; a line of unexpected shape is skipped.
pub fn count_clients(tcp: &str, tcp6: &str, local_port: u16, internal: &[IpAddr]) -> u32 {
    let internal: HashSet<IpAddr> = internal.iter().copied().map(normalise).collect();
    let mut seen: HashSet<IpAddr> = HashSet::new();
    for text in [tcp, tcp6] {
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 4 || cols[3] != "01" {
                continue;
            }
            let (Some((_, lport)), Some((rip, _))) = (split_addr(cols[1]), split_addr(cols[2])) else { continue };
            if u16::from_str_radix(lport, 16) != Ok(local_port) {
                continue;
            }
            if let Some(ip) = parse_ip(rip).map(normalise) {
                if !internal.contains(&ip) {
                    seen.insert(ip);
                }
            }
        }
    }
    seen.len() as u32
}

fn split_addr(s: &str) -> Option<(&str, &str)> {
    let (ip, port) = s.split_once(':')?;
    Some((ip, port))
}

/// `/proc/net/tcp*` print each 32-bit word of the address in host (little-endian) order.
fn parse_ip(hex: &str) -> Option<IpAddr> {
    let word = |s: &str| u32::from_str_radix(s, 16).ok().map(u32::to_le_bytes);
    match hex.len() {
        8 => Some(IpAddr::V4(Ipv4Addr::from(word(hex)?))),
        32 => {
            let mut b = [0u8; 16];
            for i in 0..4 {
                b[i * 4..i * 4 + 4].copy_from_slice(&word(hex.get(i * 8..i * 8 + 8)?)?);
            }
            Some(IpAddr::V6(Ipv6Addr::from(b)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[test]
    fn license_sn_parsed() {
        assert_eq!(parse_license_sn(br#"{"sn":"AB12","x":"y"}"#).as_deref(), Some("AB12"));
        assert_eq!(parse_license_sn(b"not json"), None);
        assert_eq!(parse_license_sn(br#"{"other":1}"#), None);
        assert_eq!(parse_license_sn(br#"{"sn":""}"#), None);
        assert_eq!(parse_license_sn(br#"{"sn":5}"#), None);
    }

    #[test]
    fn hostapd_lines_keep_only_two() {
        let t = "interface=wlan0\nssid=S50_AB12\nwpa_passphrase=hunter2hunter2\nwpa_key_mgmt=WPA-PSK\n\
                 ignore_broadcast_ssid=0\nssid=second\n";
        let (ssid, serc) = parse_hostapd_lines(t);
        assert_eq!(ssid.as_deref(), Some("S50_AB12"));
        assert_eq!(serc.as_deref(), Some("WPA-PSK"));
        assert!(!format!("{ssid:?}{serc:?}").contains("hunter2"));
        assert_eq!(parse_hostapd_lines("interface=wlan0\n"), (None, None));
        assert_eq!(parse_hostapd_lines("ssid=a\r\n").0.as_deref(), Some("a"));
    }

    #[test]
    fn mac_shapes() {
        assert_eq!(parse_mac("aa:bb:cc:dd:ee:ff\n").as_deref(), Some("aa:bb:cc:dd:ee:ff"));
        assert_eq!(parse_mac("AA:BB:CC:DD:EE:FF").as_deref(), Some("aa:bb:cc:dd:ee:ff"));
        for bad in ["", "aa:bb:cc:dd:ee", "aa:bb:cc:dd:ee:fg", "aabbccddeeff", "aa:bb:cc:dd:ee:ff:00"] {
            assert_eq!(parse_mac(bad), None, "{bad}");
        }
    }

    fn xml(inner: &str) -> String {
        format!("<?xml version=\"1.0\"?>\n<setting2 date=\"x\">\n <imager date=\"y\">\n  <guest_enable type=\"8\">false</guest_enable>\n{inner}\n </imager>\n</setting2>\n")
    }

    #[test]
    fn xml_lock_reads_elements() {
        let on = xml("<connect_lock><is_enable type=\"8\">true</is_enable><password>secret</password></connect_lock>");
        assert_eq!(
            xml_lock(&on),
            LockSetting { present: true, enabled: Some(true), password: Some("secret".into()) }
        );
        let off = xml("<connect_lock><is_enable>false</is_enable></connect_lock>");
        assert_eq!(xml_lock(&off), LockSetting { present: true, enabled: Some(false), password: None });
        assert_eq!(xml_lock(&xml("")), LockSetting::default());
        // First occurrence wins; an empty password is no password; entities are decoded.
        let dup = xml("<connect_lock><is_enable>true</is_enable><password>one</password><password>two</password></connect_lock>");
        assert_eq!(xml_lock(&dup).password.as_deref(), Some("one"));
        let empty = xml("<connect_lock><is_enable>true</is_enable><password></password></connect_lock>");
        assert_eq!(xml_lock(&empty).password, None);
        let ent = xml("<connect_lock><is_enable>1</is_enable><password>a&amp;b</password></connect_lock>");
        assert_eq!(xml_lock(&ent).password.as_deref(), Some("a&b"));
    }

    #[test]
    fn xml_lock_ignores_other_paths_and_garbage() {
        // The same element names elsewhere in the tree are not the lock.
        let other = "<setting2><network><connect_lock><is_enable>true</is_enable></connect_lock></network></setting2>";
        assert_eq!(xml_lock(other), LockSetting::default());
        for junk in ["", "<", "<<<>>>", "<setting2><imager><connect_lock><is_enable>true", "\u{0}\u{1}<a"] {
            let _ = xml_lock(junk); // must not panic
        }
        let comment = xml("<!-- <connect_lock><is_enable>true</is_enable></connect_lock> -->");
        assert_eq!(xml_lock(&comment), LockSetting::default());
    }

    #[test]
    fn lock_rules() {
        assert_eq!(lock_fields(&LockSetting::default()), (Some(false), None));
        let off = LockSetting { present: true, enabled: Some(false), password: Some("x".into()) };
        assert_eq!(lock_fields(&off), (Some(false), None));
        let on = LockSetting { present: true, enabled: Some(true), password: Some("abc".into()) };
        assert_eq!(lock_fields(&on), (Some(true), Some("900150983cd24fb0d6963f7d28e17f72".into())));
        let nopw = LockSetting { present: true, enabled: Some(true), password: None };
        assert_eq!(lock_fields(&nopw), (None, None));
        let junk = LockSetting { present: true, enabled: None, password: None };
        assert_eq!(lock_fields(&junk), (None, None));
    }

    fn le(ip: [u8; 4]) -> String {
        format!("{:08X}", u32::from_le_bytes(ip))
    }

    fn line4(local: ([u8; 4], u16), remote: ([u8; 4], u16), st: &str) -> String {
        format!("   0: {}:{:04X} {}:{:04X} {st} 00000000:00000000 00:00000000 00000000  1000 0 1 1\n", le(local.0), local.1, le(remote.0), remote.1)
    }

    const HDR: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";

    #[test]
    fn count_clients_cases() {
        let me = [10, 0, 0, 1];
        let mut t4 = String::from(HDR);
        t4 += &line4((me, 4700), ([10, 0, 0, 7], 5000), "01");
        t4 += &line4((me, 4700), ([10, 0, 0, 7], 5001), "01"); // same IP counts once
        t4 += &line4((me, 4700), ([10, 0, 0, 8], 5000), "01");
        t4 += &line4((me, 4701), ([10, 0, 0, 9], 5000), "01"); // other port
        t4 += &line4((me, 4700), ([10, 0, 0, 10], 5000), "06"); // not ESTABLISHED
        t4 += &line4((me, 4700), ([127, 0, 0, 1], 5000), "01"); // internal
        t4 += "garbage line\n   9: short\n";
        assert_eq!(count_clients(&t4, "", 4700, &[IpAddr::V4(Ipv4Addr::LOCALHOST)]), 2);
        assert_eq!(count_clients("", "", 4700, &[]), 0);
    }

    #[test]
    fn count_clients_ipv6_mapped_and_internal() {
        // ::ffff:10.0.0.7 as /proc prints it: words in little-endian order.
        let mapped = format!("0000000000000000FFFF0000{}", le([10, 0, 0, 7]));
        let local = "00000000000000000000000001000000"; // ::1 listening side
        let t6 = format!(
            "{HDR}   0: {local}:125C {mapped}:C350 01 0:0 0:0 0 0 0 1 1\n   1: {local}:125C 00000000000000000000000001000000:C351 01 0:0 0:0 0 0 0 1 1\n"
        );
        // The mapped peer counts as its IPv4 address; ::1 is internal when localhost is ::1.
        let internal = [IpAddr::V6(Ipv6Addr::LOCALHOST)];
        assert_eq!(count_clients("", &t6, 4700, &internal), 1);
        // The same peer over IPv4 and IPv6-mapped is one client.
        let mut t4 = String::from(HDR);
        t4 += &line4(([10, 0, 0, 1], 4700), ([10, 0, 0, 7], 1), "01");
        assert_eq!(count_clients(&t4, &t6, 4700, &internal), 1);
    }

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Dir {
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!("fsd-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
            std::fs::create_dir_all(&p).unwrap();
            Dir(p)
        }
        fn put(&self, name: &str, body: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::write(&p, body).unwrap();
            p
        }
        fn paths(&self) -> Paths {
            Paths {
                license: self.put("license", r#"{"sn":"AB12CD34","k":"v"}"#),
                ap_conf: self.put("wlan0.conf", "ssid=S50_AB12CD34\nwpa_passphrase=topsecretpass\nwpa_key_mgmt=WPA-PSK\n"),
                bssid: self.put("addr", "aa:bb:cc:dd:ee:ff\n"),
                settings_xml: self.put("imager.xml", &xml("")),
                tcp: self.put("tcp", HDR),
                tcp6: self.put("tcp6", HDR),
                device_tree: self.put("model", "ZWO SeeStar S30P Board V0.1\0"),
                models: self.put("models.json", r#"[{"match":"S30P Board","fields":{"product_model":"Seestar S30P","can_star_mode_sel_cam":true}}]"#),
            }
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn quiet(p: Paths) -> HostSources {
        HostSources::with_logger(p, Box::new(|_| {}))
    }

    #[test]
    fn read_fields_with_fixture_dir() {
        let d = Dir::new();
        let f = quiet(d.paths()).read_fields();
        assert_eq!(f.sn.as_deref(), Some("AB12CD34"));
        assert_eq!(f.product_model.as_deref(), Some("Seestar S30P"));
        assert_eq!(f.can_star_mode_sel_cam, Some(true));
        assert_eq!(f.ssid.as_deref(), Some("S50_AB12CD34"));
        assert_eq!(f.serc.as_deref(), Some("WPA-PSK"));
        assert_eq!(f.bssid.as_deref(), Some("aa:bb:cc:dd:ee:ff"));
        assert!(f.is_verified);
        assert_eq!(f.tcp_client_num, Some(0));
        assert_eq!((f.connect_lock, f.password), (Some(false), None));
    }

    #[test]
    fn missing_sources_omit_their_fields() {
        let d = Dir::new();
        let mut p = d.paths();
        std::fs::remove_file(&p.license).unwrap();
        let f = quiet(p.clone()).read_fields();
        assert_eq!(f.sn, None);
        assert!(!f.is_verified);
        assert_eq!(f.ssid.as_deref(), Some("S50_AB12CD34"));
        p = d.paths();
        std::fs::remove_file(&p.ap_conf).unwrap();
        let f = quiet(p.clone()).read_fields();
        assert_eq!((f.ssid, f.serc), (None, None));
        assert!(f.is_verified, "an unreadable AP file must not make a licensed unit unverified");
        assert_eq!(f.sn.as_deref(), Some("AB12CD34"));
        // A board with no table row, and a licence whose sn is not in the AP name.
        p = d.paths();
        std::fs::write(&p.device_tree, "ZWO SeeStar S50v2 Board\0").unwrap();
        std::fs::write(&p.ap_conf, "ssid=S50_OTHER\n").unwrap();
        let f = quiet(p).read_fields();
        assert_eq!((f.product_model, f.can_star_mode_sel_cam), (None, None));
        assert!(!f.is_verified);
    }

    #[test]
    fn lock_enabled_is_reported_with_md5() {
        let d = Dir::new();
        let p = d.paths();
        std::fs::write(&p.settings_xml, xml("<connect_lock><is_enable>true</is_enable><password>abc</password></connect_lock>")).unwrap();
        let f = quiet(p).read_fields();
        assert_eq!((f.connect_lock, f.password.as_deref()), (Some(true), Some("900150983cd24fb0d6963f7d28e17f72")));
    }

    #[test]
    fn omissions_are_logged_once_without_contents() {
        let d = Dir::new();
        let p = d.paths();
        std::fs::remove_file(&p.license).unwrap();
        let lines: Arc<Mutex<Vec<String>>> = Arc::default();
        let sink = lines.clone();
        let h = HostSources::with_logger(p, Box::new(move |m| sink.lock().unwrap().push(m.to_string())));
        h.read_fields();
        h.read_fields();
        let got = lines.lock().unwrap().clone();
        assert_eq!(got.iter().filter(|l| l.contains("omitting sn")).count(), 1, "{got:?}");
        assert!(got.iter().all(|l| !l.contains("topsecretpass") && !l.contains("AB12CD34")), "{got:?}");
    }
}
