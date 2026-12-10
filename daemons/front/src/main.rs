// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_front::config;
use std::path::PathBuf;

fn usage(arg: &str) -> ! {
    eprintln!("freestar-front: unexpected argument {arg}; usage: freestar-front [--config <path>]");
    std::process::exit(2);
}

fn main() {
    let mut cfg_path = PathBuf::from("/home/pi/freestar/front.json");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" => cfg_path = PathBuf::from(args.next().unwrap_or_else(|| usage(&a))),
            _ => usage(&a),
        }
    }
    let cfg = config::read(&cfg_path);
    // Fail closed: with no usable key the service exits, its redirect is never added, and 4700 stays direct.
    let Some(path) = cfg.public_key.as_deref() else {
        eprintln!("freestar-front: no public_key in {}; refusing to start", cfg_path.display());
        std::process::exit(1);
    };
    let Some(_key) = std::fs::read_to_string(path).ok().and_then(|t| seestar_crypto::parse_public_key(&t)) else {
        eprintln!("freestar-front: cannot read an RSA public key from {path}; refusing to start");
        std::process::exit(1);
    };
    eprintln!(
        "freestar-front: key loaded; port {} to {} for up to {} clients, but the network layer is not built yet",
        cfg.listen_port, cfg.upstream, cfg.max_clients
    );
}
