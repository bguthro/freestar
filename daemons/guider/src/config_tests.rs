// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn with(text: &str) -> Config {
    let p = std::env::temp_dir().join(format!("guider-config-{}-{}.json", std::process::id(), text.len()));
    std::fs::write(&p, text).unwrap();
    let c = read(&p);
    let _ = std::fs::remove_file(&p);
    c
}

#[test]
fn missing_file_and_garbage_give_the_s50_defaults() {
    assert_eq!(read(Path::new("/nonexistent/guider.json")), Config::default());
    assert_eq!(with("not json"), Config::default());
    assert_eq!(Config::default().device, "/dev/ttyS3");
}

#[test]
fn members_are_read_and_bad_ones_keep_their_defaults() {
    let c = with(r#"{"device":"/dev/ttyUSB0","mount_name":"Other","admission":"signed"}"#);
    assert_eq!((c.device.as_str(), c.mount_name.as_str(), c.admission), ("/dev/ttyUSB0", "Other", Admission::Signed));
    let c = with(r#"{"device":"ttyS3","mount_name":"a\"b","admission":"maybe"}"#);
    assert_eq!(c, Config::default());
}
