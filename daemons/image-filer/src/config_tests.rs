use super::*;
use crate::testutil::TempDir;

fn cfg(content: Option<&str>) -> Config {
    let d = TempDir::new();
    let p = d.path().join("image-filer.json");
    if let Some(c) = content {
        std::fs::write(&p, c).unwrap();
    }
    read(&p)
}

#[test]
fn missing_file_means_write() {
    assert_eq!(cfg(None).thumbnails, ThumbPolicy::Write);
}

#[test]
fn never_and_write_are_read() {
    assert_eq!(cfg(Some(r#"{"thumbnails":"never"}"#)).thumbnails, ThumbPolicy::Never);
    assert_eq!(cfg(Some(r#"{"thumbnails":"write"}"#)).thumbnails, ThumbPolicy::Write);
}

#[test]
fn invalid_values_fall_back_to_write() {
    assert_eq!(cfg(Some(r#"{"thumbnails":"sometimes"}"#)).thumbnails, ThumbPolicy::Write);
    assert_eq!(cfg(Some(r#"{"thumbnails":7}"#)).thumbnails, ThumbPolicy::Write);
    assert_eq!(cfg(Some("not json")).thumbnails, ThumbPolicy::Write);
    assert_eq!(cfg(Some("[]")).thumbnails, ThumbPolicy::Write);
    assert_eq!(cfg(Some("{}")).thumbnails, ThumbPolicy::Write);
}
