// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_discovery::host::{HostSources, Paths};
use freestar_discovery::server::{bind, serve};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() {
    let mut listen: SocketAddr = ([0, 0, 0, 0], 4720).into();
    let mut paths = Paths::default();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let v = args.next().unwrap_or_else(|| usage(&a));
        let p = PathBuf::from(&v);
        match a.as_str() {
            "--listen" => listen = v.parse().unwrap_or_else(|_| usage(&a)),
            "--license" => paths.license = p,
            "--ap-conf" => paths.ap_conf = p,
            "--bssid" => paths.bssid = p,
            "--settings" => paths.settings_xml = p,
            "--tcp" => paths.tcp = p,
            "--tcp6" => paths.tcp6 = p,
            "--device-tree" => paths.device_tree = p,
            "--models" => paths.models = p,
            _ => usage(&a),
        }
    }
    // Bind-first: if something else holds the port (a previous instance, ZWO's imager), keep trying
    // rather than exit, and never share it; the unit's TimeoutStartSec bounds the wait.
    let mut result = bind(listen);
    for _ in 0..40 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        result = bind(listen);
    }
    let sock = match result {
        Ok(s) => s,
        Err(e) => {
            eprintln!("freestar-discovery: cannot bind {listen}: {e}");
            std::process::exit(1);
        }
    };
    notify_ready();
    eprintln!("freestar-discovery: listening on {listen}");
    serve(sock, Arc::new(HostSources::new(paths)), Instant::now(), Arc::new(AtomicBool::new(false)));
}

/// sd_notify READY=1 (the unit is Type=notify, so `Before=freestar-stock-world` means the port is
/// bound, not just that the process started). No-op outside systemd. A copy of the file server's:
/// a fourth daemon should factor it out.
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
    eprintln!(
        "freestar-discovery: bad argument {bad}\nusage: freestar-discovery [--listen ADDR:PORT] [--license F] [--ap-conf F] \
         [--bssid F] [--settings F] [--tcp F] [--tcp6 F] [--device-tree F] [--models F]"
    );
    std::process::exit(2);
}
