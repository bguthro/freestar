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

#[test]
fn license_values_in_the_stock_logs_are_redacted_and_nothing_else_is() {
    let line = "12-7_20:15:59.599052 [ParsePlusLicense]sn:a1b2c3d4, cpuId:, auth_code:00112233445566778899aabbccddeeff, digest:RkFLRS1ESUdFU1QtRk9SLVRFU1RTLU9OTFktMDEyMzQ=, sign:FAKEPREFIX123+/AAA==\n";
    let other = "12-7_20:16:00.000000 [Main]sn:99, design:keep, digest of the frame is fine\n";
    let f = Fake {
        kernel: Some(b"dmesg sn:123 auth_code:abc".to_vec()),
        dhcp: None,
        dns: None,
        zwo: vec![("log_imager.txt".into(), format!("before\n{line}{other}after").into_bytes())],
    };
    let got = collect(&f);
    let imager = String::from_utf8(got.iter().find(|(n, _)| n.ends_with("log_imager.txt")).unwrap().1.clone()).unwrap();
    for secret in ["a1b2c3d4", "00112233445566778899aabbccddeeff", "FAKEPREFIX123", "FAKEPREFIX123"] {
        assert!(!imager.contains(secret), "{secret} leaked");
    }
    assert!(imager.contains("[ParsePlusLicense]sn:<redacted>, cpuId:<redacted>, auth_code:<redacted>, digest:<redacted>, sign:<redacted>\n"));
    assert!(imager.starts_with("before\n") && imager.ends_with("after"), "other lines are kept");
    assert!(imager.contains(other), "lines that are not license lines are untouched");
    // only the stock files are rewritten: the kernel log is passed through as it is
    assert_eq!(got.iter().find(|(n, _)| n.ends_with("dmesg.txt")).unwrap().1, b"dmesg sn:123 auth_code:abc");
}

const SN: &str = "a1b2c3d4";
const AUTH: &str = "00112233445566778899aabbccddeeff";
const DIGEST: &str = "RkFLRS1ESUdFU1QtRk9SLVRFU1RTLU9OTFktMDEyMzQ=";

fn popen_lines() -> String {
    format!(
        "12-7_20:33:00.181740 [run_popen]popen output(sign_ba..., 66ms):{AUTH}\n\
         12-7_20:33:00.181862 [run_popen]popen cmd:dgst_str_fn=/tmp/zwo/dgst.str;echo -n \"{SN}{AUTH}\" | openssl dgst -sha256 -hmac \"zwo.asiair\"|cut -f2 -d ' '\n\
         12-7_20:33:00.257363 [run_popen]popen output(dgst_st..., 75ms):{DIGEST}\n\
         12-7_20:33:00.257731 [run_popen]popen cmd:cat /etc/version:\n"
    )
}

fn imager(text: String) -> String {
    let f = Fake { kernel: None, dhcp: None, dns: None, zwo: vec![("log_imager.txt".into(), text.into_bytes())] };
    String::from_utf8(collect(&f).remove(0).1).unwrap()
}

#[test]
fn the_license_check_shell_lines_are_redacted_even_without_the_license_line() {
    let out = imager(popen_lines());
    for s in [SN, AUTH, DIGEST] {
        assert!(!out.contains(s), "{s} leaked");
    }
    assert!(out.contains("popen output(sign_ba..., 66ms):<redacted>\n"));
    assert!(out.contains("echo -n \"<redacted>\" | openssl dgst -sha256"));
    assert!(out.contains("popen output(dgst_st..., 75ms):<redacted>\n"));
    assert!(out.contains("popen cmd:cat /etc/version:\n"), "unrelated popen lines are kept");
}

#[test]
fn values_learned_from_a_license_line_are_removed_everywhere_in_every_stock_log() {
    let license = format!("[ParsePlusLicense]sn:{SN}, cpuId:, auth_code:{AUTH}, digest:{DIGEST}, sign:SIGNVALUE123456\n");
    let f = Fake {
        kernel: None,
        dhcp: None,
        dns: None,
        zwo: vec![
            ("log_imager.txt".into(), format!("{license}later the serial {SN} and sign SIGNVALUE123456 turn up\n").into_bytes()),
            ("log_guider.txt".into(), format!("guider saw {AUTH} here\n").into_bytes()),
        ],
    };
    let all: String = collect(&f).into_iter().map(|(_, b)| String::from_utf8(b).unwrap()).collect();
    for s in [SN, AUTH, DIGEST, "SIGNVALUE123456"] {
        assert!(!all.contains(s), "{s} leaked");
    }
    assert!(all.contains("later the serial <redacted> and sign <redacted> turn up"));
}

#[test]
fn wifi_and_app_credentials_in_the_stock_logs_are_redacted_and_benign_lines_are_not() {
    let log = concat!(
        "12-7_20:45:40.1 [Net]iw dev uap0 info\n",
        "\tssid=Fake-Net\n",
        "\tkey=Zz9-fake-ap-pass\n",
        "\tkey_mgmt=WPA-PSK\n",
        "12-7_20:45:41.2 [LoadStringSetting]password=hunter22\n",
        "12-7_20:45:41.3 [LoadStringSetting]scope_name=Seestar\n",
        "12-7_20:45:42.4 [do_notify1]<-4700:{\"result\":{\"password\":\"abc123\",\"x\":1,\"psk\": \"pre shared\"}}\n",
        "12-7_20:45:43.5 [do_notify1]<-4700:{\"result\":{\"key_envelope\":{\"version\":1,\"cipher\":\"aes\",\"data\":\"BLOBBLOB\"},\"other\":2}}\n",
        "12-7_20:45:44.6 later the access point passphrase Zz9-fake-ap-pass shows up\n",
        "12-7_20:45:45.7 [WaitReq]init key 5;scope_is_moving\n",
        "[   1.0] Key type asymmetric registered\n",
        "wpa_passphrase=\n",
    );
    let out = imager(log.to_string());
    for secret in ["Zz9-fake-ap-pass", "hunter22", "abc123", "pre shared", "BLOBBLOB"] {
        assert!(!out.contains(secret), "{secret} leaked");
    }
    assert!(out.contains("\tssid=Fake-Net\n"), "the network name stays, as agreed");
    assert!(out.contains("\tkey=<redacted>\n\tkey_mgmt=WPA-PSK\n"));
    assert!(out.contains("[LoadStringSetting]password=<redacted>\n"));
    assert!(out.contains("[LoadStringSetting]scope_name=Seestar\n"), "other settings are kept");
    assert!(out.contains("\"password\":\"<redacted>\",\"x\":1,\"psk\": \"<redacted>\""));
    assert!(out.contains("\"key_envelope\":{<redacted>},\"other\":2"), "the envelope's contents are replaced as a whole");
    assert!(out.contains("later the access point passphrase <redacted> shows up"));
    for kept in ["[WaitReq]init key 5;scope_is_moving\n", "[   1.0] Key type asymmetric registered\n", "wpa_passphrase=\n"] {
        assert!(out.contains(kept), "{kept:?} must be untouched");
    }
}
