use super::*;
use crate::testutil::TempDir;

struct Fake {
    kernel: Option<Vec<u8>>,
    dhcp: Option<Vec<u8>>,
    dns: Option<Vec<u8>>,
    zwo: Vec<(String, Vec<u8>)>,
}

impl Sources for Fake {
    fn kernel(&self) -> Option<Vec<u8>> {
        self.kernel.clone()
    }
    fn unit(&self, unit: &str) -> Option<Vec<u8>> {
        match unit {
            "dhcpcd.service" => self.dhcp.clone(),
            "dnsmasq.service" => self.dns.clone(),
            _ => panic!("unexpected unit {unit}"),
        }
    }
    fn zwo_logs(&self) -> Vec<(String, Vec<u8>)> {
        self.zwo.clone()
    }
}

fn names(v: &[(String, Vec<u8>)]) -> Vec<&str> {
    v.iter().map(|(n, _)| n.as_str()).collect()
}

#[test]
fn collect_names_match_stock() {
    let f = Fake { kernel: Some(b"k".to_vec()), dhcp: Some(b"d".to_vec()), dns: Some(b"n".to_vec()), zwo: vec![("log_imager.txt".into(), b"i".to_vec())] };
    let c = collect(&f);
    assert_eq!(
        names(&c),
        ["tmp/zwo/log/dmesg.txt", "tmp/zwo/log/dhcpcd.txt", "tmp/zwo/log/dnsmasq.txt", "tmp/zwo/log/log_imager.txt"]
    );
}

#[test]
fn logs_omit_unreadable_sources() {
    let f = Fake { kernel: None, dhcp: Some(b"d".to_vec()), dns: None, zwo: vec![] };
    assert_eq!(names(&collect(&f)), ["tmp/zwo/log/dhcpcd.txt"]);
    let none = Fake { kernel: None, dhcp: None, dns: None, zwo: vec![] };
    assert!(collect(&none).is_empty());
}

#[test]
fn journal_reads_only_log_star_txt_and_never_planted_secrets() {
    let d = TempDir::new();
    d.write("log_imager.txt", b"imager line");
    d.write("log_guider-3.txt", b"guider line");
    d.write("wpa_supplicant.log", b"wpa_passphrase=SECRET-PASSPHRASE");
    d.write("hostapd.log", b"hostapd SECRET-PASSPHRASE");
    d.write("dump/imager/settings.dat", b"SECRET-PASSPHRASE");
    d.write("notes.txt", b"SECRET-PASSPHRASE");
    d.write("log_x.bin", b"SECRET-PASSPHRASE");
    let j = Journal { zwo_log_dir: d.path().to_path_buf() };
    let mut got = j.zwo_logs();
    got.sort();
    assert_eq!(names(&got), ["log_guider-3.txt", "log_imager.txt"]);
    for (_, b) in &got {
        assert!(!String::from_utf8_lossy(b).contains("SECRET"));
    }
}

#[test]
fn journal_with_a_missing_log_dir_is_empty() {
    let j = Journal { zwo_log_dir: PathBuf::from("/nonexistent/zwo/log") };
    assert!(j.zwo_logs().is_empty());
}

#[test]
fn autorun_picks_only_matching_names() {
    let d = TempDir::new();
    d.write("log/Autorun_Log_2026-12-07_01-02-03.txt", b"a");
    d.write("log/Autorun_Log_2026-12-06_01-02-03.txt", b"b");
    d.write("log/other.txt", b"x");
    d.write("log/Autorun_Log_x.bak", b"x");
    d.write("elsewhere/Autorun_Log_z.txt", b"x");
    let got = autorun(d.path());
    assert_eq!(names(&got), ["Autorun_Log_2026-12-06_01-02-03.txt", "Autorun_Log_2026-12-07_01-02-03.txt"]);
    assert!(autorun(&d.path().join("nothing")).is_empty());
}
