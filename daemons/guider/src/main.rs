// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_guider::bridge::{spawn_raw, Bridge, Control};
use freestar_guider::config;
use freestar_guider::methods::Guider;
use freestar_guider::mount::{DeviceSerial, Mount, Opener, Serial};
use freestar_guider::server::{bind, serve, Hub, Options};
use std::net::TcpListener;
use std::os::unix::fs::OpenOptionsExt;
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

/// `O_NOCTTY`: opening the serial device must not make it this daemon's controlling terminal (the Linux value).
#[cfg(target_os = "linux")]
const O_NOCTTY: i32 = 0o400;
#[cfg(not(target_os = "linux"))]
const O_NOCTTY: i32 = 0;

fn main() {
    let (mut json, mut control, mut raw) = ("0.0.0.0:4400".to_string(), "0.0.0.0:4040".to_string(), "0.0.0.0:4030".to_string());
    let mut cfg_path = PathBuf::from("/home/pi/freestar/guider.json");
    let mut otlp: Option<String> = None;
    let mut metrics: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let v = args.next().unwrap_or_else(|| usage(&a));
        match a.as_str() {
            "--listen" => json = v,
            "--control" => control = v,
            "--bridge" => raw = v,
            "--config" => cfg_path = PathBuf::from(v),
            "--otlp" => otlp = Some(v),
            "--metrics" => metrics = Some(v),
            _ => usage(&a),
        }
    }
    let cfg = config::read(&cfg_path);
    let device = cfg.device.clone();
    // The line is opened on first use, set to 115200 8N1 raw (the kernel leaves it at 9600 cooked and nothing else sets
    // it), and reopened after `disconnect`. Failing to open it is an error on that request, not a reason to stop serving.
    let opener: Opener = Box::new(move || {
        let f = std::fs::OpenOptions::new().read(true).write(true).custom_flags(O_NOCTTY).open(&device)?;
        freestar_guider::mount::configure_line(&f)?;
        Ok(Box::new(DeviceSerial(f)) as Box<dyn Serial>)
    });
    let mount = Arc::new(Mount::new(None).with_opener(opener));
    let hub = Hub::new();
    let engine = freestar_guider::guiding::Engine::new(freestar_guider::guiding::SimCfg { mount_name: cfg.mount_name.clone(), ..Default::default() }, hub.clone());
    let host = Arc::new(freestar_guider::host::SystemHost::new("/usr/share/zoneinfo".into(), "/home/pi/freestar/timezone-request".into()));
    let guider = Arc::new(Guider::new(mount.clone(), &cfg.mount_name).with_hub(hub.clone()).with_engine(engine).with_host(host, cfg_path.clone()).with_sound(|prompt| freestar_guider::limits::play(freestar_guider::limits::IMAGER, prompt)).with_site(cfg.site).with_dec_takeup(cfg.dec_takeup_arcmin).with_charger(|| std::fs::read_to_string("/sys/class/power_supply/charger/online").is_ok_and(|v| v.trim() == "1")));
    spawn_startup(mount.clone(), guider.clone(), cfg.site);
    let key = cfg.public_key.as_deref().and_then(|p| match std::fs::read_to_string(p).ok().and_then(|t| freestar_guider::bridge::parse_public_key(&t)) {
        Some(k) => Some(k),
        None => {
            eprintln!("freestar-guider: cannot read an RSA public key from {p}; signed admission will verify nobody");
            None
        }
    });
    let bridge = Bridge::with_key(mount, cfg.admission, key);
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
    let handler: Arc<dyn freestar_guider::server::Handler> = if cfg.trace {
        eprintln!("freestar-guider: request trace on (method and reply code only)");
        Arc::new(freestar_guider::trace::Traced::new(guider, |line| eprintln!("freestar-guider: req {line}")))
    } else {
        guider
    };
    // a span for each request, when a collector is given (`--otlp http://HOST:4318`)
    let handler: Arc<dyn freestar_guider::server::Handler> = match freestar_telemetry::Tracer::from_endpoint(otlp.as_deref(), "freestar-guider", "freestar-guider") {
        Some(tracer) => Arc::new(freestar_guider::trace::Spanned::new(handler, tracer)),
        None => handler,
    };
    let handler: Arc<dyn freestar_guider::server::Handler> = match metrics.as_deref() {
        Some(addr) => {
            let registry = freestar_telemetry::Registry::new();
            freestar_telemetry::serve_or_warn(registry.clone(), Some(addr), "freestar-guider");
            Arc::new(freestar_guider::trace::Counted::new(handler, registry))
        }
        None => handler,
    };
    serve(l_json, handler, hub, Options::default());
}

fn usage(bad: &str) -> ! {
    eprintln!("freestar-guider: bad argument {bad}\nusage: freestar-guider [--listen ADDR:PORT] [--control ADDR:PORT] [--bridge ADDR:PORT] [--config FILE] [--otlp URL] [--metrics ADDR:PORT]");
    std::process::exit(2);
}

/// What the stock guider does by itself: once the mount answers, give it the time and site. A mount that does not
/// answer is waited for, every 10 s, indefinitely; a refused command stops it (repeating would override the client).
fn spawn_startup(mount: Arc<Mount>, guider: Arc<Guider>, site: Option<(f64, f64)>) {
    std::thread::spawn(move || {
        let pause = Duration::from_secs(2);
        match freestar_guider::startup::run_until_done(&mount, site, || freestar_guider::host::local_clock(None), 15, pause, Duration::from_secs(10), None) {
            Ok(()) => {
                if let Some((lat, lon)) = site {
                    guider.remember_site(lat, lon);
                }
                guider.announce_mode();
                eprintln!("freestar-guider: mount start-up done (time{})", if site.is_some() { " and site set" } else { " set, no site configured" });
            }
            Err(e) => eprintln!("freestar-guider: mount start-up stopped ({e:?}); the time and site are left to the imager"),
        }
    });
}
