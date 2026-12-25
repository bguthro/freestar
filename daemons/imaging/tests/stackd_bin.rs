//! The `freestar-stackd` binary itself: what it does when it starts.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A unit with no solver tiles (none were built for it): the service must come up and listen, not exit (systemd then started it
/// again for ever, seen on a unit 2026-12-24). A tile index that is there but broken is still refused.
#[test]
fn it_starts_and_listens_on_a_unit_with_no_tile_index() {
    let dir = std::env::temp_dir().join(format!("freestar-stackd-bin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("tiles")).unwrap();
    let control = dir.join("stack.sock");
    let args = |tiles: &std::path::Path| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_freestar-stackd"));
        c.args(["--album", dir.to_str().unwrap(), "--tiles", tiles.to_str().unwrap(), "--camera", dir.join("camera.sock").to_str().unwrap(), "--control", control.to_str().unwrap()]);
        c.stdout(Stdio::null()).stderr(Stdio::piped());
        c
    };
    let mut child = args(&dir.join("tiles")).spawn().unwrap();
    let t = Instant::now();
    while !control.exists() && t.elapsed() < Duration::from_secs(10) {
        assert!(child.try_wait().unwrap().is_none(), "the service exited instead of listening");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(control.exists(), "no control socket after 10 s");
    child.kill().unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("no tile index"), "it says so once: {}", String::from_utf8_lossy(&out.stderr));
    std::fs::write(dir.join("tiles/tiles.json"), "not json").unwrap();
    let status = args(&dir.join("tiles")).stderr(Stdio::null()).status().unwrap();
    assert_eq!(status.code(), Some(2), "a broken index is a configuration error");
    std::fs::remove_dir_all(&dir).unwrap();
}
