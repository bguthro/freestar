//! `freestar-capture`: take raw frames from the S50's sensor and write them as stock-format FITS.
//!
//! Run it only with the stock world stopped (one process can stream the sensor). One JSON line per frame on stdout.

use freestar_camera::capture::{capture, MAX_COUNT};
use freestar_camera::error::CaptureError;
use freestar_camera::fits::{to_bytes, write_new, Meta};
use freestar_camera::frame::mean;
use freestar_camera::sensor::{check_gain, exposure_lines};
use serde_json::json;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "usage: freestar-capture --out DIR --exposure-us N --gain N [--count N] [--type bias|dark|light] \
[--node PATH] [--subdev PATH]";

struct Args {
    out: PathBuf,
    exposure_us: String,
    gain: String,
    count: String,
    kind: &'static str,
    node: PathBuf,
    subdev: PathBuf,
}

/// `Ok(None)` for `-h`; `Err` carries nothing: the caller prints the usage line.
fn parse(args: &[String]) -> Result<Option<Args>, ()> {
    let mut out = None;
    let mut exposure = None;
    let mut gain = None;
    let mut count = "1".to_string();
    let mut kind = "Dark";
    let mut node = PathBuf::from("/dev/video1");
    let mut subdev = PathBuf::from("/dev/v4l-subdev2");
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => return Ok(None),
            "--out" => out = Some(PathBuf::from(it.next().ok_or(())?)),
            "--exposure-us" => exposure = Some(it.next().ok_or(())?.clone()),
            "--gain" => gain = Some(it.next().ok_or(())?.clone()),
            "--count" => count = it.next().ok_or(())?.clone(),
            "--type" => {
                kind = match it.next().ok_or(())?.as_str() {
                    "bias" => "Bias",
                    "dark" => "Dark",
                    "light" => "Light",
                    _ => return Err(()),
                }
            }
            "--node" => node = PathBuf::from(it.next().ok_or(())?),
            "--subdev" => subdev = PathBuf::from(it.next().ok_or(())?),
            _ => return Err(()),
        }
    }
    Ok(Some(Args { out: out.ok_or(())?, exposure_us: exposure.ok_or(())?, gain: gain.ok_or(())?, count, kind, node, subdev }))
}

fn fail(e: CaptureError) -> ExitCode {
    println!("{}", json!({"ok": false, "reason": e.reason()}));
    ExitCode::from(1)
}

fn plain(path: &Path) -> bool {
    path.components().all(|c| !matches!(c, Component::ParentDir))
}

#[cfg(target_os = "linux")]
fn open(node: &Path, subdev: &Path) -> Result<freestar_camera::v4l2::Camera, CaptureError> {
    freestar_camera::v4l2::install_signal_handlers();
    freestar_camera::v4l2::Camera::open(node, subdev)
}

#[cfg(not(target_os = "linux"))]
fn open(_: &Path, _: &Path) -> Result<NoCamera, CaptureError> {
    Err(CaptureError::NoNode)
}

#[cfg(not(target_os = "linux"))]
struct NoCamera;

#[cfg(not(target_os = "linux"))]
impl freestar_camera::device::Device for NoCamera {
    fn set_controls(&mut self, _: u32, _: u32) -> Result<(), CaptureError> {
        Err(CaptureError::NoNode)
    }
    fn start(&mut self) -> Result<(), CaptureError> {
        Err(CaptureError::NoNode)
    }
    fn next_frame(&mut self) -> Result<freestar_camera::frame::RawFrame, CaptureError> {
        Err(CaptureError::NoNode)
    }
    fn stop(&mut self) {}
}

fn run(a: Args) -> Result<(), CaptureError> {
    // Everything that can be wrong with the arguments is checked before the camera or the disk is touched.
    let exposure_us: u64 = a.exposure_us.parse().map_err(|_| CaptureError::BadExposure)?;
    let gain: u32 = a.gain.parse().map_err(|_| CaptureError::BadGain)?;
    let count: u32 = a.count.parse().map_err(|_| CaptureError::BadCount)?;
    exposure_lines(exposure_us)?;
    check_gain(gain)?;
    if count == 0 || count > MAX_COUNT {
        return Err(CaptureError::BadCount);
    }
    if !plain(&a.out) {
        return Err(CaptureError::WriteFailed);
    }
    let t0 = Instant::now();
    // The camera is released at the end of this block, before any file is written.
    let frames = {
        let mut camera = open(&a.node, &a.subdev)?;
        capture(&mut camera, exposure_us, gain, count)?
    };
    let t_capture_ms = t0.elapsed().as_secs_f64() * 1000.0;
    std::fs::create_dir_all(&a.out).map_err(|_| CaptureError::WriteFailed)?;
    let meta = Meta { exposure_s: exposure_us as f64 / 1e6, gain, imagetyp: a.kind.to_string(), filter: None, object: None };
    for (i, frame) in frames.iter().enumerate() {
        let name = format!("{}_{}us_g{}_{}.fit", a.kind.to_lowercase(), exposure_us, gain, i + 1);
        write_new(&a.out.join(&name), &to_bytes(frame, &meta)?)?;
        println!(
            "{}",
            json!({"ok": true, "file": name, "exposure_us": exposure_us, "gain": gain, "mean": mean(frame),
                   "t_capture_ms": t_capture_ms})
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse(&args) {
        Ok(None) => {
            eprintln!("{USAGE}");
            ExitCode::SUCCESS
        }
        Err(()) => {
            eprintln!("{USAGE}");
            ExitCode::from(1)
        }
        Ok(Some(a)) => match run(a) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(e),
        },
    }
}
