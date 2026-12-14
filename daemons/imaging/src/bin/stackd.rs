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

fn main() -> ExitCode {
    let mut album = PathBuf::from("/boot/Image");
    let mut tiles = RunOptions::default().tiles_dir;
    let mut camera = PathBuf::from("/run/freestar/camera.sock");
    let mut control = PathBuf::from("/run/freestar/stack.sock");
    let mut metrics: Option<String> = None;
    let mut otlp: Option<String> = None;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match (a.as_str(), it.next()) {
            ("--album", Some(v)) => album = PathBuf::from(v),
            ("--tiles", Some(v)) => tiles = PathBuf::from(v),
            ("--camera", Some(v)) => camera = PathBuf::from(v),
            ("--control", Some(v)) => control = PathBuf::from(v),
            ("--metrics", Some(v)) => metrics = Some(v.clone()),
            ("--otlp", Some(v)) => otlp = Some(v.clone()),
            ("-h" | "--help", _) => {
                eprintln!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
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
    if let Some(dir) = control.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(m) = std::fs::symlink_metadata(&control) {
        if m.file_type().is_socket() {
            let _ = std::fs::remove_file(&control);
        } else {
            eprintln!("freestar-stackd: {} exists and is not a socket", control.display());
            return ExitCode::from(1);
        }
    }
    let listener = match UnixListener::bind(&control) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-stackd: cannot bind {}: {e}", control.display());
            return ExitCode::from(1);
        }
    };
    let _ = std::fs::set_permissions(&control, std::fs::Permissions::from_mode(0o660));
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
