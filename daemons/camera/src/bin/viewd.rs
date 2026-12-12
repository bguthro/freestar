//! `freestar-viewd`: the live view. Serves stock's 4800 frame protocol on a TCP address and the three view methods on a
//! Unix control socket, from frames the camera service streams. Run it with the stock world stopped, after `freestar-camerad`.
//! A command, not a service: nothing starts it.

use std::process::ExitCode;

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    use freestar_camera::client::Stream;
    use freestar_camera::sensor::sensor_gain_for_stock;
    use freestar_camera::view::control::{serve_control, Opener, Source, ViewService};
    use freestar_camera::view::{hub::Hub, server, state::STOCK_GAIN};
    use std::net::TcpListener;
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    const USAGE: &str = "usage: freestar-viewd [--listen ADDR:PORT] [--camera SOCKET] [--control SOCKET]";
    let mut listen = "127.0.0.1:4810".to_string();
    let mut camera = PathBuf::from("/run/freestar/camera.sock");
    let mut control = PathBuf::from("/run/freestar/view.sock");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match (a.as_str(), it.next()) {
            ("--listen", Some(v)) => listen = v.clone(),
            ("--camera", Some(v)) => camera = PathBuf::from(v),
            ("--control", Some(v)) => control = PathBuf::from(v),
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
    let Ok(gain) = sensor_gain_for_stock(STOCK_GAIN) else { return ExitCode::from(1) };
    let tcp = match TcpListener::bind(&listen) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-viewd: cannot listen on {listen}: {e}");
            return ExitCode::from(1);
        }
    };
    if let Some(dir) = control.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(m) = std::fs::symlink_metadata(&control) {
        if m.file_type().is_socket() {
            let _ = std::fs::remove_file(&control);
        } else {
            eprintln!("freestar-viewd: {} exists and is not a socket", control.display());
            return ExitCode::from(1);
        }
    }
    let unix = match UnixListener::bind(&control) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-viewd: cannot bind {}: {e}", control.display());
            return ExitCode::from(1);
        }
    };
    let _ = std::fs::set_permissions(&control, std::fs::Permissions::from_mode(0o660));
    let open: Opener = Box::new(move || {
        // Stock's star view: 0.5 s frames.
        let mut s = Stream::open(&camera, 500_000, gain, Duration::from_secs(15))?;
        let source: Source = Box::new(move || s.next_frame());
        Ok(source)
    });
    freestar_camera::v4l2::install_signal_handlers();
    let hub = Arc::new(Hub::default());
    let svc = Arc::new(ViewService::new(hub.clone(), open));
    let stop = Arc::new(AtomicBool::new(false));
    let t = {
        let (h, s) = (hub, stop.clone());
        std::thread::spawn(move || server::serve(&tcp, h, s))
    };
    let c = {
        let (svc, s) = (svc.clone(), stop.clone());
        std::thread::spawn(move || serve_control(&unix, &svc, &s))
    };
    while !freestar_camera::v4l2::interrupted() {
        std::thread::sleep(Duration::from_millis(200));
    }
    stop.store(true, Ordering::SeqCst);
    svc.shutdown();
    let _ = (t.join(), c.join());
    let _ = std::fs::remove_file(&control);
    ExitCode::SUCCESS
}

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("freestar-viewd runs on the unit only");
    ExitCode::from(1)
}
