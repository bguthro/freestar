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
    freestar_sdnotify::ready();
    eprintln!("freestar-image-filer: listening on {listen}");
    serve(listener, env, Options::default());
}

fn usage(bad: &str) -> ! {
    eprintln!("freestar-image-filer: bad argument {bad}\nusage: freestar-image-filer [--listen ADDR:PORT] [--image-root DIR] [--config FILE] [--zwo-log-dir DIR]");
    std::process::exit(2);
}
