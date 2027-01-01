// SPDX-License-Identifier: GPL-3.0-or-later
//! `freestar-opticsd`: the only mover of the filter wheel and the focuser while the camera hand-over is on. One JSON request and reply per
//! connection on its control socket, as the view and stack daemons have it.

use freestar_optics::focuser::{focal_pos, EafDevice, EafFocuser, EafXml};
use freestar_optics::service::Optics;
use freestar_optics::wheel::{PwmGpio, Wheel};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const USAGE: &str = "usage: freestar-opticsd [--control SOCKET] [--settings FILE] | --release";

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

fn serve(optics: &Optics, mut s: UnixStream) {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
    let mut line = String::new();
    let ok = s.try_clone().ok().is_some_and(|c| BufReader::new(c.take(4096)).read_line(&mut line).is_ok());
    let reply = match serde_json::from_str::<Value>(line.trim()) {
        Ok(v) if ok => optics.call(v["method"].as_str().unwrap_or(""), &v["params"], v["id"].as_u64().unwrap_or(0)),
        _ => json!({"jsonrpc": "2.0", "error": "bad request", "code": 100}),
    };
    let _ = writeln!(s, "{reply}");
}

fn main() -> ExitCode {
    let mut control = PathBuf::from("/run/freestar/optics.sock");
    let mut settings = PathBuf::from("/home/pi/freestar/optics.json");
    let args: Vec<String> = std::env::args().skip(1).collect();
    // the unit's ExecStopPost: nothing is left driven however the daemon ended
    if args == ["--release"] {
        return match PwmGpio::open("/dev/pwm-gpio-misc").and_then(|g| Wheel::new(g).release()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("freestar-opticsd: release: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match (a.as_str(), it.next()) {
            ("--control", Some(v)) => control = PathBuf::from(v),
            ("--settings", Some(v)) => settings = PathBuf::from(v),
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
    let fail = |what: &str| {
        eprintln!("freestar-opticsd: {what}");
        ExitCode::FAILURE
    };
    let (eaf, gpio) = match (EafDevice::open("/dev/eaf-misc"), PwmGpio::open("/dev/pwm-gpio-misc")) {
        (Ok(e), Ok(g)) => (e, g),
        (Err(e), _) | (_, Err(e)) => return fail(e),
    };
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        let handler = stop as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::signal(libc::SIGTERM, handler);
        libc::signal(libc::SIGINT, handler);
    }
    if std::fs::symlink_metadata(&control).is_ok_and(|m| m.file_type().is_socket()) {
        let _ = std::fs::remove_file(&control);
    }
    let listener = match UnixListener::bind(&control) {
        Ok(l) => l,
        Err(e) => return fail(&format!("cannot bind {}: {e}", control.display())),
    };
    let _ = std::fs::set_permissions(&control, std::fs::Permissions::from_mode(0o660));
    let mut focuser = EafFocuser::new(eaf, EafXml("/home/pi/.ZWO/eaf.xml".into()));
    let _ = std::fs::create_dir_all("/run/freestar");
    focuser.marker = Some("/run/freestar/focuser-moving".into());
    let mut optics = Optics::new(Box::new(focuser), Box::new(Wheel::new(gpio)), settings);
    optics.closed_mark = Some("/run/freestar/wheel-closed".into());
    optics.start(Path::new("/tmp/zwo/eaf_inited"), focal_pos(Path::new("/home/pi/.ZWO/ASIAIR_imager.xml")));
    let _ = listener.set_nonblocking(true);
    freestar_sdnotify::ready();
    while !STOP.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((s, _)) => serve(&optics, s),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    // a motor must not be left driven: let a move in progress finish (the longest is homing, a few seconds)
    let end = Instant::now() + Duration::from_secs(15);
    while !optics.idle() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_file(&control);
    ExitCode::SUCCESS
}
