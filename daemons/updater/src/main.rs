// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_updater::install::CommandInstaller;
use freestar_updater::server::{serve, Config};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn main() {
    let mut control = 4350u16;
    let mut upload = 4361u16;
    let mut staging = PathBuf::from("/run/freestar/system/upload");
    let mut freestar = PathBuf::from("/usr/bin/freestar");
    let mut systemctl = PathBuf::from("systemctl");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let v = args.next().unwrap_or_else(|| usage(&a));
        match a.as_str() {
            "--control-port" => control = v.parse().unwrap_or_else(|_| usage(&a)),
            "--upload-port" => upload = v.parse().unwrap_or_else(|_| usage(&a)),
            "--staging" => staging = PathBuf::from(v),
            "--freestar" => freestar = PathBuf::from(v),
            "--systemctl" => systemctl = PathBuf::from(v),
            _ => usage(&a),
        }
    }
    let cfg = Config {
        control: ([0, 0, 0, 0], control).into(),
        upload: ([0, 0, 0, 0], upload).into(),
        staging,
        idle_conn: Duration::from_secs(15),
        idle_recv: Duration::from_secs(10),
    };
    // Bind-first: if something else holds the ports (ZWO's updater, a previous instance), keep
    // trying for a while rather than exit; the unit's TimeoutStartSec bounds the wait.
    let inst = Arc::new(CommandInstaller { freestar, systemctl, check_timeout: Duration::from_secs(180) });
    let mut result = serve(cfg_clone(&cfg), inst.clone());
    for _ in 0..40 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        result = serve(cfg_clone(&cfg), inst.clone());
    }
    match result {
        Ok(h) => {
            notify_ready();
            eprintln!("freestar-updater: listening on {} and {}", h.control_addr, h.upload_addr);
            loop {
                std::thread::park();
            }
        }
        Err(e) => {
            eprintln!("freestar-updater: cannot start: {e}");
            std::process::exit(1);
        }
    }
}

fn cfg_clone(c: &Config) -> Config {
    Config {
        control: c.control,
        upload: c.upload,
        staging: c.staging.clone(),
        idle_conn: c.idle_conn,
        idle_recv: c.idle_recv,
    }
}

/// sd_notify READY=1 (the unit is Type=notify, so `Before=freestar-stock-world` means
/// "the ports are bound", not just "the process started"). No-op outside systemd.
fn notify_ready() {
    use std::os::unix::net::UnixDatagram;
    let Some(path) = std::env::var_os("NOTIFY_SOCKET") else { return };
    let path = path.to_string_lossy().into_owned();
    let Ok(sock) = UnixDatagram::unbound() else { return };
    #[cfg(target_os = "linux")]
    if let Some(name) = path.strip_prefix('@') {
        use std::os::linux::net::SocketAddrExt;
        use std::os::unix::net::SocketAddr;
        if let Ok(a) = SocketAddr::from_abstract_name(name.as_bytes()) {
            let _ = sock.send_to_addr(b"READY=1", &a);
        }
        return;
    }
    let _ = sock.send_to(b"READY=1", &path);
}

fn usage(bad: &str) -> ! {
    eprintln!("freestar-updater: bad argument {bad}\nusage: freestar-updater [--control-port N] [--upload-port N] [--staging DIR] [--freestar PATH] [--systemctl PATH]");
    std::process::exit(2);
}
