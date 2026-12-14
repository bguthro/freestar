//! `freestar-stackd`: the live stack (and `start_auto_focuse`, which sweeps the focuser and needs `/dev/eaf-misc`). Starts, grows and saves a stack from the camera service's frames; the methods are on a Unix
//! control socket. Run it with the stock world stopped, after `freestar-camerad`. A command, not a service: nothing starts it.

use freestar_camera::client::Stream;
use freestar_camera::sensor::sensor_gain_for_stock;
use freestar_imaging::register::Pose;
use freestar_imaging::stackd::{serve_control, Opener, Solve, Source, StackService};
use freestar_solver::solve::{RunOptions, SolveReport, Solver};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const USAGE: &str = "usage: freestar-stackd [--album DIR] [--tiles DIR] [--camera SOCKET] [--control SOCKET] [--metrics ADDR] [--otlp URL]";

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn on_signal(_: i32) {
    STOP.store(true, Ordering::SeqCst);
}

#[derive(Debug)]
struct Args {
    album: PathBuf,
    tiles: PathBuf,
    camera: PathBuf,
    control: PathBuf,
    metrics: Option<String>,
    otlp: Option<String>,
    help: bool,
}

/// Every option takes a value, except `-h` and `--help`. Any other argument is a usage error.
fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args {
        album: PathBuf::from("/boot/Image"),
        tiles: RunOptions::default().tiles_dir,
        camera: PathBuf::from("/run/freestar/camera.sock"),
        control: PathBuf::from("/run/freestar/stack.sock"),
        metrics: None,
        otlp: None,
        help: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match (arg.as_str(), it.next()) {
            ("--album", Some(v)) => a.album = PathBuf::from(v),
            ("--tiles", Some(v)) => a.tiles = PathBuf::from(v),
            ("--camera", Some(v)) => a.camera = PathBuf::from(v),
            ("--control", Some(v)) => a.control = PathBuf::from(v),
            ("--metrics", Some(v)) => a.metrics = Some(v.clone()),
            ("--otlp", Some(v)) => a.otlp = Some(v.clone()),
            ("-h" | "--help", _) => {
                a.help = true;
                return Ok(a);
            }
            _ => return Err(USAGE.to_string()),
        }
    }
    Ok(a)
}

/// Binds the control socket (mode 0660), replacing a stale socket but never any other kind of file.
fn bind_control(control: &std::path::Path) -> Result<UnixListener, String> {
    if let Some(dir) = control.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(m) = std::fs::symlink_metadata(control) {
        if !m.file_type().is_socket() {
            return Err(format!("{} exists and is not a socket", control.display()));
        }
        let _ = std::fs::remove_file(control);
    }
    let listener = UnixListener::bind(control).map_err(|e| format!("cannot bind {}: {e}", control.display()))?;
    let _ = std::fs::set_permissions(control, std::fs::Permissions::from_mode(0o660));
    Ok(listener)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Args { album, tiles, camera, control, metrics, otlp, help } = match parse(&args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    if help {
        eprintln!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let mut solver = match Solver::new(&tiles) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("freestar-stackd: {}: {e}", tiles.display());
            return ExitCode::from(2);
        }
    };
    let opts_tiles = tiles.clone();
    let solve: Solve = Box::new(move |frame, hint| {
        let opts = RunOptions { tiles_dir: opts_tiles.clone(), hint, ..RunOptions::default() };
        match solver.solve_frame(frame, &opts) {
            SolveReport::Solved(s) => Ok(Pose::from(&s)),
            SolveReport::Failed(f) => Err(f.reason),
        }
    });
    let open: Opener = Box::new(move |exposure_us, stock_gain| {
        let gain = sensor_gain_for_stock(stock_gain)?;
        let wait = Duration::from_micros(exposure_us * 2) + Duration::from_secs(20);
        let mut s = Stream::open(&camera, exposure_us, gain, wait)?;
        let source: Source = Box::new(move || s.next_frame());
        Ok(source)
    });
    let listener = match bind_control(&control) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-stackd: {e}");
            return ExitCode::from(1);
        }
    };
    unsafe {
        libc_signal(libc_sigint(), on_signal);
        libc_signal(libc_sigterm(), on_signal);
    }
    let registry = freestar_telemetry::Registry::new();
    freestar_telemetry::serve_or_warn(registry.clone(), metrics.as_deref(), "freestar-stackd");
    let mut service = StackService::new(album, open, solve).with_metrics(registry).with_focuser(|| {
        // Opened for each auto-focus run, so the driver node is held only while one runs. The position is stock's own file.
        let device = freestar_imaging::focuser::EafDevice::open("/dev/eaf-misc")?;
        let store = freestar_imaging::focuser::EafXml(PathBuf::from("/home/pi/.ZWO/eaf.xml"));
        Ok(Box::new(freestar_imaging::focuser::EafFocuser::new(device, store)) as Box<dyn freestar_imaging::focus::Focuser + Send>)
    })
    .with_focus_centre(|| freestar_imaging::focuser::factory_focal_pos(std::path::Path::new("/home/pi/.ZWO/ASIAIR_imager.xml")));
    if let Some(tracer) = freestar_telemetry::Tracer::from_endpoint(otlp.as_deref(), "freestar-stackd", "freestar-stackd") {
        service = service.with_tracer(tracer);
    }
    let svc = Arc::new(service);
    let stop = AtomicBool::new(false);
    std::thread::scope(|sc| {
        sc.spawn(|| serve_control(&listener, &svc, &stop));
        while !STOP.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(200));
        }
        stop.store(true, Ordering::SeqCst);
    });
    svc.shutdown();
    let _ = std::fs::remove_file(&control);
    ExitCode::SUCCESS
}

extern "C" {
    #[link_name = "signal"]
    fn c_signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
}
unsafe fn libc_signal(sig: i32, h: extern "C" fn(i32)) {
    c_signal(sig, h);
}
fn libc_sigint() -> i32 {
    2
}
fn libc_sigterm() -> i32 {
    15
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Args, String> {
        parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn no_arguments_gives_the_defaults() {
        let a = p(&[]).unwrap();
        assert_eq!(a.album, PathBuf::from("/boot/Image"));
        assert_eq!(a.camera, PathBuf::from("/run/freestar/camera.sock"));
        assert_eq!(a.control, PathBuf::from("/run/freestar/stack.sock"));
        assert_eq!((a.metrics, a.otlp), (None, None));
    }

    #[test]
    fn every_option_takes_its_value() {
        let a = p(&["--album", "/a", "--tiles", "/t", "--camera", "/c", "--control", "/k", "--metrics", "127.0.0.1:9", "--otlp", "http://x"]).unwrap();
        assert_eq!((a.album, a.tiles, a.camera, a.control), (PathBuf::from("/a"), PathBuf::from("/t"), PathBuf::from("/c"), PathBuf::from("/k")));
        assert_eq!((a.metrics.as_deref(), a.otlp.as_deref()), (Some("127.0.0.1:9"), Some("http://x")));
    }

    #[test]
    fn an_unknown_option_or_a_missing_value_is_a_usage_error() {
        assert_eq!(p(&["--spin"]).unwrap_err(), USAGE);
        assert_eq!(p(&["--album"]).unwrap_err(), USAGE);
        assert_eq!(p(&["--control", "/k", "extra"]).unwrap_err(), USAGE);
    }

    #[test]
    fn help_is_not_an_error() {
        assert!(matches!(parse(&["--help".to_string()]), Ok(a) if a.help));
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("freestar-stackd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn binding_makes_the_directory_and_a_group_writable_socket() {
        let d = dir("bind");
        let path = d.join("sub/stack.sock");
        let _l = bind_control(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o660);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn binding_replaces_a_stale_socket() {
        let d = dir("stale");
        let path = d.join("stack.sock");
        drop(bind_control(&path).unwrap());
        assert!(path.exists(), "the first listener left its socket file behind");
        let _l = bind_control(&path).unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn binding_refuses_to_replace_a_file_that_is_not_a_socket() {
        let d = dir("file");
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join("stack.sock");
        std::fs::write(&path, "precious").unwrap();
        let e = bind_control(&path).unwrap_err();
        assert!(e.contains("is not a socket"), "{e}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "precious");
        let _ = std::fs::remove_dir_all(&d);
    }
}
