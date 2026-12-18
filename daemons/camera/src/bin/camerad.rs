//! `freestar-camerad`: serves raw frames to local clients on a Unix socket, one at a time.
//!
//! Run it only with the stock world stopped (one process can stream the sensor). A command, not a service: nothing starts it.

use std::process::ExitCode;

#[cfg(target_os = "linux")]
const USAGE: &str = "usage: freestar-camerad [--socket PATH] [--node PATH] [--subdev PATH] [--metrics ADDR] [--otlp URL]";

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    use freestar_camera::{service::serve_traced, v4l2};
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    // frame files an earlier run left behind (it crashed or was killed) hold RAM until they are removed
    let stale = freestar_camera::shm::remove_stale(&freestar_camera::shm::dir());
    if stale > 0 {
        eprintln!("freestar-camerad: removed {stale} frame file(s) an earlier run left");
    }
    let mut socket = PathBuf::from("/run/freestar/camera.sock");
    let mut node = PathBuf::from("/dev/video1");
    let mut subdev = PathBuf::from("/dev/v4l-subdev2");
    let mut metrics: Option<String> = None;
    let mut otlp: Option<String> = None;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let value = |it: &mut std::slice::Iter<String>| it.next().map(PathBuf::from);
        match a.as_str() {
            "-h" | "--help" => {
                eprintln!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--metrics" => match it.next() {
                Some(v) => metrics = Some(v.clone()),
                None => {
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                }
            },
            "--otlp" => match it.next() {
                Some(v) => otlp = Some(v.clone()),
                None => {
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                }
            },
            "--socket" | "--node" | "--subdev" => match value(&mut it) {
                Some(p) => match a.as_str() {
                    "--socket" => socket = p,
                    "--node" => node = p,
                    _ => subdev = p,
                },
                None => {
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                }
            },
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    if socket.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    if let Some(dir) = socket.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Replace a leftover socket from an earlier run, but never any other kind of file.
    if let Ok(m) = std::fs::symlink_metadata(&socket) {
        if m.file_type().is_socket() {
            let _ = std::fs::remove_file(&socket);
        } else {
            eprintln!("freestar-camerad: {} exists and is not a socket", socket.display());
            return ExitCode::from(1);
        }
    }
    let listener = match UnixListener::bind(&socket) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-camerad: cannot bind {}: {e}", socket.display());
            return ExitCode::from(1);
        }
    };
    let _ = std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o660));
    v4l2::install_signal_handlers();
    let mut open = || v4l2::Camera::open(&node, &subdev);
    let registry = freestar_telemetry::Registry::new();
    freestar_telemetry::serve_or_warn(registry.clone(), metrics.as_deref(), "freestar-camerad");
    let counters = freestar_camera::metrics::CameraMetrics::new(&registry);
    // a span for each capture and each stream, when a collector is given
    let tracer = freestar_telemetry::Tracer::from_endpoint(otlp.as_deref(), "freestar-camerad", "freestar-camerad");
    serve_traced(&listener, &mut open, &v4l2::interrupted, &counters, tracer.as_ref());
    if let Some(t) = &tracer {
        t.flush();
    }
    let _ = std::fs::remove_file(&socket);
    ExitCode::SUCCESS
}

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("freestar-camerad runs on the unit only");
    ExitCode::from(1)
}
