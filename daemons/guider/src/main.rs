// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_guider::bridge::{spawn_raw, Bridge, Control};
use freestar_guider::config;
use freestar_guider::methods::Guider;
use freestar_guider::mount::{DeviceSerial, Mount, Opener, Serial};
use freestar_guider::server::{bind, serve, Hub, Options};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn bind_retry(addr: &str) -> TcpListener {
    // Bind-first: if something else holds the port (a previous instance, the stock guider), keep trying rather
    // than exit and never share it; the unit's TimeoutStartSec bounds the wait.
    let mut result = bind(addr);
    for _ in 0..40 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        result = bind(addr);
    }
    match result {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-guider: cannot bind {addr}: {e}");
            std::process::exit(1);
        }
    }
}

fn main() {
    let (mut json, mut control, mut raw) = ("0.0.0.0:4400".to_string(), "0.0.0.0:4040".to_string(), "0.0.0.0:4030".to_string());
    let mut cfg_path = PathBuf::from("/home/pi/freestar/guider.json");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let v = args.next().unwrap_or_else(|| usage(&a));
        match a.as_str() {
            "--listen" => json = v,
            "--control" => control = v,
            "--bridge" => raw = v,
            "--config" => cfg_path = PathBuf::from(v),
            _ => usage(&a),
        }
    }
    let cfg = config::read(&cfg_path);
    let device = cfg.device.clone();
    // The line is opened on first use, set to 115200 8N1 raw (the kernel leaves it at 9600 cooked and nothing else sets
    // it), and reopened after `disconnect`. Failing to open it is an error on that request, not a reason to stop serving.
    let opener: Opener = Box::new(move || {
        let f = std::fs::OpenOptions::new().read(true).write(true).open(&device)?;
        freestar_guider::mount::configure_line(&f)?;
        Ok(Box::new(DeviceSerial(f)) as Box<dyn Serial>)
    });
    let mount = Arc::new(Mount::new(None).with_opener(opener));
    let hub = Hub::new();
    let engine = freestar_guider::guiding::Engine::new(freestar_guider::guiding::SimCfg { mount_name: cfg.mount_name.clone(), ..Default::default() }, hub.clone());
    let guider = Arc::new(Guider::new(mount.clone(), &cfg.mount_name).with_hub(hub.clone()).with_engine(engine));
    let bridge = Bridge::new(mount, cfg.admission);
    let (l_json, l_ctl, l_raw) = (bind_retry(&json), bind_retry(&control), bind_retry(&raw));
    let _raw = match spawn_raw(l_raw, bridge.clone(), 8) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("freestar-guider: cannot start the bridge: {e}");
            std::process::exit(1);
        }
    };
    let ctl_hub = Hub::new();
    let ctl = Arc::new(Control(bridge));
    std::thread::spawn(move || serve(l_ctl, ctl, ctl_hub, Options::default()));
    freestar_sdnotify::ready();
    eprintln!("freestar-guider: listening on {json}, {control}, {raw}");
    serve(l_json, guider, hub, Options::default());
}

fn usage(bad: &str) -> ! {
    eprintln!("freestar-guider: bad argument {bad}\nusage: freestar-guider [--listen ADDR:PORT] [--control ADDR:PORT] [--bridge ADDR:PORT] [--config FILE]");
    std::process::exit(2);
}
