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
    freestar_sdnotify::ready();
    eprintln!("freestar-discovery: listening on {listen}");
    serve(sock, Arc::new(HostSources::new(paths)), Instant::now(), Arc::new(AtomicBool::new(false)));
}

fn usage(bad: &str) -> ! {
    eprintln!(
        "freestar-discovery: bad argument {bad}\nusage: freestar-discovery [--listen ADDR:PORT] [--license F] [--ap-conf F] \
         [--bssid F] [--settings F] [--tcp F] [--tcp6 F] [--device-tree F] [--models F]"
    );
    std::process::exit(2);
}
