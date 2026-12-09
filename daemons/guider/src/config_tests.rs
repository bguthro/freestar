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

#[test]
fn the_site_is_optional_and_must_be_a_real_latitude_and_longitude() {
    assert_eq!(Config::default().site, None);
    assert_eq!(with(r#"{"site":{"lat":10.5,"lon":-20.25}}"#).site, Some((10.5, -20.25)));
    assert_eq!(with(r#"{"site":{"lat":91.0,"lon":0.0}}"#).site, None);
    assert_eq!(with(r#"{"site":{"lat":10.0}}"#).site, None);
}

#[test]
fn the_request_trace_is_off_unless_asked_for() {
    assert!(!Config::default().trace);
    assert!(with(r#"{"trace":true}"#).trace);
    assert!(!with(r#"{"trace":"yes"}"#).trace);
}

#[test]
fn public_key_must_be_an_absolute_path() {
    assert_eq!(with(r#"{"public_key":"/home/pi/freestar/bridge.pem"}"#).public_key.as_deref(), Some("/home/pi/freestar/bridge.pem"));
    assert_eq!(with(r#"{"public_key":"bridge.pem"}"#).public_key, None);
    assert_eq!(with(r#"{"public_key":5}"#).public_key, None);
    assert_eq!(with("{}").public_key, None);
}
