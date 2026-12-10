// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::test_support::tmpdir;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_missing_file_loads_empty() {
    let d = tmpdir();
    let s = State::load(&d.join("system.json"));
    assert_eq!(s.get("anything"), None);
}

#[test]
fn values_survive_a_save_and_load() {
    let d = tmpdir();
    let p = d.join("system.json");
    let mut s = State::load(&p);
    s.set("set_setting", json!({"lang": "en"}));
    s.save().unwrap();
    assert_eq!(State::load(&p).get("set_setting"), Some(&json!({"lang": "en"})));
}

#[test]
fn the_saved_file_is_mode_0600_even_over_a_wider_one() {
    let d = tmpdir();
    let p = d.join("system.json");
    std::fs::write(&p, "{}").unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    // a stale, wider temp file from an earlier crash must not lend its mode
    std::fs::write(temp_path(&p), "{}").unwrap();
    std::fs::set_permissions(temp_path(&p), std::fs::Permissions::from_mode(0o666)).unwrap();
    let mut s = State::load(&p);
    s.set("k", json!(1));
    s.save().unwrap();
    assert_eq!(mode(&p), 0o600);
    assert!(!temp_path(&p).exists(), "the temp file is renamed into place");
}

#[test]
fn a_crash_between_the_temp_write_and_the_rename_leaves_the_old_file() {
    let d = tmpdir();
    let p = d.join("system.json");
    let mut s = State::load(&p);
    s.set("k", json!("old"));
    s.save().unwrap();
    s.set("k", json!("new"));
    // the first half of save, then "crash": no rename
    let tmp = s.write_temp().unwrap();
    assert_eq!(tmp.parent(), p.parent(), "the temp file is in the same folder");
    assert_eq!(State::load(&p).get("k"), Some(&json!("old")));
    // the next full save replaces the leftover temp and lands
    s.save().unwrap();
    assert_eq!(State::load(&p).get("k"), Some(&json!("new")));
}

#[test]
fn a_malformed_file_loads_empty() {
    let d = tmpdir();
    let p = d.join("system.json");
    std::fs::write(&p, "{broken").unwrap();
    assert_eq!(State::load(&p).get("k"), None);
    std::fs::write(&p, "[1,2]").unwrap();
    assert_eq!(State::load(&p).get("k"), None);
}
