// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_image_filer::logs::Journal;
use freestar_image_filer::methods::Env;
use freestar_image_filer::server::{bind, serve, Options};
use freestar_image_filer::store::Store;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn main() {
    let mut listen = "0.0.0.0:4801".to_string();
    let mut root = PathBuf::from("/boot/Image");
    let mut config = PathBuf::from("/home/pi/freestar/image-filer.json");
    let mut zwo_logs = PathBuf::from("/tmp/zwo/log");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let v = args.next().unwrap_or_else(|| usage(&a));
        match a.as_str() {
            "--listen" => listen = v,
            "--image-root" => root = PathBuf::from(v),
            "--config" => config = PathBuf::from(v),
            "--zwo-log-dir" => zwo_logs = PathBuf::from(v),
            _ => usage(&a),
        }
    }
    // Bind-first: if something else holds the port (a previous instance, ZWO's imager), keep trying rather
    // than exit and never share it; the unit's TimeoutStartSec bounds the wait.
    let mut result = bind(&listen);
    for _ in 0..40 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        result = bind(&listen);
    }
    let listener = match result {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-image-filer: cannot bind {listen}: {e}");
            std::process::exit(1);
        }
    };
    let env = Arc::new(Env { store: Store::new(root), config_path: config, sources: Box::new(Journal { zwo_log_dir: zwo_logs }) });
    notify_ready();
    eprintln!("freestar-image-filer: listening on {listen}");
    serve(listener, env, Options::default());
}

/// sd_notify READY=1 (the unit is Type=notify, so `Before=freestar-stock-world` means the port is bound, not
/// just that the process started). No-op outside systemd. A copy of discovery's: a fourth daemon should factor it out.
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
    eprintln!("freestar-image-filer: bad argument {bad}\nusage: freestar-image-filer [--listen ADDR:PORT] [--image-root DIR] [--config FILE] [--zwo-log-dir DIR]");
    std::process::exit(2);
}
