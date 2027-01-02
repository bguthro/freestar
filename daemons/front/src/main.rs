// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_front::{config, net};
use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn usage(arg: &str) -> ! {
    eprintln!("freestar-front: unexpected argument {arg}; usage: freestar-front [--config <path>] [--metrics <addr:port>]");
    std::process::exit(2);
}

fn main() {
    let mut cfg_path = PathBuf::from("/home/pi/freestar/front.json");
    let mut args = std::env::args().skip(1);
    let mut metrics: Option<String> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" => cfg_path = PathBuf::from(args.next().unwrap_or_else(|| usage(&a))),
            "--metrics" => metrics = Some(args.next().unwrap_or_else(|| usage(&a))),
            _ => usage(&a),
        }
    }
    let cfg = config::read(&cfg_path);
    // Fail closed: with no usable key the service exits, its redirect is never added, and 4700 stays direct.
    let Some(path) = cfg.public_key.as_deref() else {
        eprintln!("freestar-front: no public_key in {}; refusing to start", cfg_path.display());
        std::process::exit(1);
    };
    let Some(key) = std::fs::read_to_string(path).ok().and_then(|t| seestar_crypto::parse_public_key(&t)) else {
        eprintln!("freestar-front: cannot read an RSA public key from {path}; refusing to start");
        std::process::exit(1);
    };
    // Bind-first: if something else still holds the port (a previous instance), keep trying for up to 20 s rather
    // than exit; the unit's TimeoutStartSec bounds the wait.
    let addr = (Ipv4Addr::UNSPECIFIED, cfg.listen_port);
    let mut result = TcpListener::bind(addr);
    for _ in 0..40 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        result = TcpListener::bind(addr);
    }
    let listener = match result {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-front: cannot bind port {}: {e}", cfg.listen_port);
            std::process::exit(1);
        }
    };
    freestar_sdnotify::ready();
    eprintln!(
        "freestar-front: listening on port {} for {} and freestar-system at {}, up to {} clients",
        cfg.listen_port, cfg.upstream, cfg.system, cfg.max_clients
    );
    if let Some(setting) = cfg.stack_dither.clone() {
        let stock = cfg.upstream;
        // 10 minutes: stock starts after us and is slow to
        std::thread::spawn(move || freestar_front::seed_stock(stock, &setting, Duration::from_secs(5), 120));
    }
    let metrics = metrics.map(|addr| {
        let registry = freestar_telemetry::Registry::new();
        freestar_telemetry::serve_or_warn(registry.clone(), Some(&addr), "freestar-front");
        registry
    });
    if let Err(e) = net::serve_with(listener, cfg, Arc::new(key), net::ServeOptions { metrics, ..Default::default() }) {
        eprintln!("freestar-front: {e}");
        std::process::exit(1);
    }
}
