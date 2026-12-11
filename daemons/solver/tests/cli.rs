// SPDX-License-Identifier: GPL-3.0-or-later
//! Exit codes of the `freestar-solve` binary.

use std::path::PathBuf;
use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_freestar-solve"))
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("freestar-solve-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A tile index whose only tile is around (0, 60).
fn tiles(dir: &std::path::Path) {
    std::fs::write(
        dir.join("tiles.json"),
        r#"{"version": 1, "catalog": "Gaia DR3", "mag_limit": 12.0, "fov_min_deg": 0.6, "fov_max_deg": 1.4,
        "tiles": [{"id": "n8-0001", "ra_deg": 0.0, "dec_deg": 60.0, "radius_deg": 8.5, "file": "n8-0001.npz"}]}"#,
    )
    .unwrap();
}

/// A blank 4 × 2 frame without RA/DEC.
fn frame(dir: &std::path::Path) -> PathBuf {
    let mut bytes = Vec::new();
    for c in ["SIMPLE  =                    T", "BITPIX  =                   16", "NAXIS   =                    2",
        "NAXIS1  =                    4", "NAXIS2  =                    2", "BZERO   =                32768", "END"]
    {
        bytes.extend_from_slice(format!("{c:<80}").as_bytes());
    }
    bytes.resize(2880 * 2, 0);
    let path = dir.join("f.fit");
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn usage_error_exits_2() {
    let out = bin().output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}

#[test]
fn missing_index_exits_2_before_any_frame() {
    let dir = tmp_dir("noindex");
    let f = frame(&dir);
    let out = bin().arg("--tiles").arg(&dir).arg(&f).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "no frame line before the index is read");
}

#[test]
fn unsolved_frame_exits_1() {
    let dir = tmp_dir("nohint");
    tiles(&dir);
    let f = frame(&dir);
    let out = bin().arg("--tiles").arg(&dir).arg(&f).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let line = String::from_utf8(out.stdout).unwrap();
    let v: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
    assert_eq!(v["reason"], "no_hint");
    assert_eq!(v["file"], "f.fit");
}

#[test]
fn bad_fits_exits_2_and_still_reports() {
    let dir = tmp_dir("bad");
    tiles(&dir);
    let good = frame(&dir);
    let bad = dir.join("bad.fit");
    std::fs::write(&bad, b"nope").unwrap();
    let out = bin().arg("--tiles").arg(&dir).arg(&bad).arg(&good).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["reason"], "bad_fits");
    assert_eq!(lines[1]["reason"], "no_hint");
}

/// A blank `w` × `h` 16-bit frame without RA/DEC, named `name`.
fn sized_frame(dir: &std::path::Path, name: &str, w: usize, h: usize) -> PathBuf {
    let mut bytes = Vec::new();
    for c in ["SIMPLE  =                    T", "BITPIX  =                   16", "NAXIS   =                    2",
        &format!("NAXIS1  = {w:>20}"), &format!("NAXIS2  = {h:>20}"), "BZERO   =                32768", "END"]
    {
        bytes.extend_from_slice(format!("{c:<80}").as_bytes());
    }
    bytes.resize(2880, b' ');
    bytes.resize(2880 + (w * h * 2).div_ceil(2880) * 2880, 0);
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn tiny_frames_are_bad_fits_and_the_batch_goes_on() {
    // Valid 16-bit frames too small for the extractor once a hint gets them past the tile check.
    let dir = tmp_dir("tiny");
    tiles(&dir);
    let sizes = [(1, 1), (4, 2), (8, 8), (16, 16), (1080, 2)];
    let mut args: Vec<PathBuf> =
        sizes.iter().map(|&(w, h)| sized_frame(&dir, &format!("tiny-{w}x{h}.fit"), w, h)).collect();
    args.push(sized_frame(&dir, "normal.fit", 1080, 1920));
    let out = bin().arg("--tiles").arg(&dir).arg("--hint").arg("1,60").args(&args).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), sizes.len() + 1);
    for line in &lines[..sizes.len()] {
        assert_eq!(line["reason"], "bad_fits", "{line}");
    }
    assert_eq!(lines[sizes.len()]["file"], "normal.fit");
    assert_eq!(lines[sizes.len()]["reason"], "too_few_stars");
}

#[test]
fn frames_at_the_size_limit_reach_the_extractor() {
    let dir = tmp_dir("edge");
    tiles(&dir);
    let args = [sized_frame(&dir, "e64x64.fit", 64, 64), sized_frame(&dir, "e1920x64.fit", 1920, 64)];
    let out = bin().arg("--tiles").arg(&dir).arg("--hint").arg("1,60").args(&args).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 2);
    for line in &lines {
        assert_eq!(line["reason"], "too_few_stars", "{line}");
    }
}
