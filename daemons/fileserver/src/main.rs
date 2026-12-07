// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_fileserver::protocol::{MAX_UPLOAD_DIR, MAX_UPLOAD_FILE};
use freestar_fileserver::server::{serve, Config};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

fn main() {
    let mut cfg = Config {
        listen: ([0, 0, 0, 0], 80).into(),
        image_root: PathBuf::from("/boot/Image"),
        // The stock world's /tmp is the host's: stock-world.sh binds it into the world.
        tmp_root: PathBuf::from("/tmp"),
        idle: Duration::from_secs(5),
        max_conns: 16,
        max_requests: 5,
        rate_reread: Duration::from_secs(20),
        max_upload_file: MAX_UPLOAD_FILE,
        max_upload_dir: MAX_UPLOAD_DIR,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let v = args.next().unwrap_or_else(|| usage(&a));
        match a.as_str() {
            "--listen" => cfg.listen = v.parse::<SocketAddr>().unwrap_or_else(|_| usage(&a)),
            "--image-root" => cfg.image_root = PathBuf::from(v),
            "--tmp-root" => cfg.tmp_root = PathBuf::from(v),
            _ => usage(&a),
        }
    }
    // Bind-first: if something else holds the port (ZWO's file server, a previous instance), keep
    // trying for a while rather than exit; the unit's TimeoutStartSec bounds the wait.
    let mut result = serve(cfg.clone());
    for _ in 0..40 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        result = serve(cfg.clone());
    }
    match result {
        Ok(h) => {
            notify_ready();
            eprintln!("freestar-fileserver: listening on {}", h.addr);
            loop {
                std::thread::park();
            }
        }
        Err(e) => {
            eprintln!("freestar-fileserver: cannot start: {e}");
            std::process::exit(1);
        }
    }
}

/// sd_notify READY=1 (the unit is Type=notify, so `Before=freestar-stock-world` means
/// "port 80 is bound", not just "the process started"). No-op outside systemd.
/// A copy of freestar-updater's: a third daemon should factor it out.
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
    eprintln!("freestar-fileserver: bad argument {bad}\nusage: freestar-fileserver [--listen ADDR:PORT] [--image-root DIR] [--tmp-root DIR]");
    std::process::exit(2);
}
