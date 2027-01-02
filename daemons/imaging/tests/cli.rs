//! `freestar-stack` as a process: usage errors, and that a bad argument touches nothing.

use std::process::Command;

fn run(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_freestar-stack")).args(args).output().unwrap();
    (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

#[test]
fn help_prints_usage_and_succeeds() {
    let (code, out, _) = run(&["--help"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("usage: freestar-stack"));
}

#[test]
fn no_frames_and_no_out_are_usage_errors() {
    assert_eq!(run(&["--out", "x"]).0, 2);
    assert_eq!(run(&["a.fit"]).0, 2);
}

#[test]
fn a_missing_tile_index_is_a_usage_error_and_creates_nothing() {
    let dir = std::env::temp_dir().join(format!("freestar-stack-cli-{}", std::process::id()));
    let out = dir.join("out");
    let (code, stdout, stderr) = run(&["--out", out.to_str().unwrap(), "--tiles", dir.join("none").to_str().unwrap(), "a.fit"]);
    assert_eq!(code, 2);
    assert!(stdout.is_empty());
    assert!(stderr.contains("freestar-stack"));
    assert!(!out.exists(), "nothing is created for a refused run");
}

/// A stack of hundreds of frames takes half an hour on the unit and printed nothing until its one JSON line: `--progress` writes a
/// line per frame to stderr (stdout stays the one line), and without it stderr stays empty.
#[test]
fn progress_is_a_line_per_frame_on_stderr_and_only_when_asked_for() {
    let dir = std::env::temp_dir().join(format!("freestar-stack-progress-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("tiles")).unwrap();
    std::fs::write(dir.join("tiles/tiles.json"), r#"{"version": 1, "catalog": "none", "mag_limit": 12.0, "fov_min_deg": 0.6, "fov_max_deg": 1.4, "tiles": []}"#).unwrap();
    let (out, tiles) = (dir.join("out"), dir.join("tiles"));
    let base = ["--out", out.to_str().unwrap(), "--tiles", tiles.to_str().unwrap()];
    // two frames that cannot be read: nothing is stacked (exit 1), but each was a frame the run went through
    let frames = [dir.join("a.fit"), dir.join("b.fit")];
    let frames: Vec<&str> = frames.iter().map(|p| p.to_str().unwrap()).collect();
    let (code, stdout, stderr) = run(&[&base[..], &["--progress"], &frames[..]].concat());
    assert_eq!(code, 1);
    assert_eq!(stdout.lines().count(), 1, "stdout is still the one JSON line: {stdout}");
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines, vec!["freestar-stack: frame 1 of 2, 0 solved", "freestar-stack: frame 2 of 2, 0 solved"]);
    let (_, _, quiet) = run(&[&base[..], &frames[..]].concat());
    assert!(quiet.is_empty(), "no progress unless asked for: {quiet}");
    std::fs::remove_dir_all(&dir).unwrap();
}


/// D97: a dark does not carry every hot pixel, so the map is filled in with one too.
#[test]
fn the_hot_map_is_filled_in_with_a_dark_too() {
    let dir = std::env::temp_dir().join(format!("freestar-stack-hot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // a raw frame as the stack daemon saves one: GRBG, the sensor's frame turned, here 64 by 32 sensor pixels
    let (w, h) = (32usize, 64usize);
    let sensor_hot = 10 * 64 + 20;
    let saved_hot = 20 * w + (w - 1 - 10);
    let write = |name: &str, level: u16, hot: u16| {
        let mut bytes = Vec::new();
        for card in ["SIMPLE  =                    T", "BITPIX  =                   16", "NAXIS   =                    2", "NAXIS1  =                   32", "NAXIS2  =                   64", "BZERO   =                32768", "BSCALE  =                    1", "BAYERPAT= 'GRBG    '", "END"] {
            bytes.extend(format!("{card:<80}").into_bytes());
        }
        bytes.resize(2880, b' ');
        for i in 0..w * h {
            let v = if i == saved_hot { hot } else { level };
            bytes.extend(((i32::from(v) - 32768) as i16).to_be_bytes());
        }
        bytes.resize(2880 + (w * h * 2).div_ceil(2880) * 2880, 0);
        std::fs::write(dir.join(name), bytes).unwrap();
        dir.join(name).to_str().unwrap().to_owned()
    };
    let (frame, dark) = (write("Light_a.fit", 2480, 40_000), write("dark.fit", 480, 480));
    let map = dir.join("hpc.bin");
    std::fs::write(&map, (sensor_hot as u32).to_le_bytes()).unwrap();
    let out = dir.join("out");
    let (code, stdout, stderr) =
        run(&["--out", out.to_str().unwrap(), "--trails", "--no-gradient", "--dark", &dark, "--hot", map.to_str().unwrap(), &frame]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let file = std::fs::read_dir(&out).unwrap().flatten().find(|f| f.path().extension().is_some_and(|e| e == "fit")).unwrap().path();
    let bytes = std::fs::read(file).unwrap();
    let max = bytes[2880..2880 + w * h * 6].chunks_exact(2).map(|b| i32::from(i16::from_be_bytes([b[0], b[1]])) + 32768).max().unwrap();
    assert!(max < 2500, "the hot pixel shows: {max}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// D31: without a solved first and last frame there is no motion to follow, and nothing is stacked as if there were.
#[test]
fn a_comet_whose_marked_frames_cannot_be_read_is_refused() {
    let dir = std::env::temp_dir().join(format!("freestar-stack-comet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("tiles")).unwrap();
    std::fs::write(dir.join("tiles/tiles.json"), r#"{"version": 1, "catalog": "none", "mag_limit": 12.0, "fov_min_deg": 0.6, "fov_max_deg": 1.4, "tiles": []}"#).unwrap();
    let (out, tiles) = (dir.join("out"), dir.join("tiles"));
    let (code, stdout, _) = run(&["--out", out.to_str().unwrap(), "--tiles", tiles.to_str().unwrap(), "--comet", "1,2,3,4", "a.fit", "b.fit"]);
    assert_eq!(code, 1);
    assert!(stdout.contains("no_comet_motion"), "{stdout}");
    assert!(!out.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
