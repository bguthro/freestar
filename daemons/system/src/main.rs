// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_system::server::{bind, serve, Options, Router};
use freestar_system::state::State;
use freestar_system::stock::StockClient;
use freestar_system::{classification, handlers, lowbatt, seed, warn_once, Broadcaster, Ctx};
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long one stock call may take.
const STOCK_TIMEOUT: Duration = Duration::from_secs(10);
/// Seeding retries start here and double up to the cap.
const SEED_FIRST: Duration = Duration::from_secs(1);
const SEED_CAP: Duration = Duration::from_secs(10);
/// The other daemons' loopback metrics ports, folded into this daemon's one port unless `--source` replaces them.
const DEFAULT_SOURCES: [(&str, &str); 4] = [("stackd", "127.0.0.1:9477"), ("camerad", "127.0.0.1:9478"), ("guider", "127.0.0.1:9480"), ("front", "127.0.0.1:9481")];
/// How often the battery and charger files are read for `--metrics`.
const POWER_EVERY: Duration = Duration::from_secs(10);

fn main() {
    let mut listen = "127.0.0.1:4706".to_string();
    let mut stock = "127.0.0.1:4700".to_string();
    let mut cls_path = PathBuf::from("/usr/share/freestar/system-classification.json");
    let mut state_path = PathBuf::from("/home/pi/freestar/system.json");
    let mut metrics: Option<String> = None;
    let mut power_root = PathBuf::from("/sys/class/power_supply");
    let mut sources: Vec<(String, String)> = Vec::new();
    let mut park_below: Option<u8> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let v = args.next().unwrap_or_else(|| usage(&a));
        match a.as_str() {
            "--listen" => listen = v,
            "--stock" => stock = v,
            "--classification" => cls_path = PathBuf::from(v),
            "--state" => state_path = PathBuf::from(v),
            "--metrics" => metrics = Some(v),
            "--power-root" => power_root = PathBuf::from(v),
            "--park-below" => park_below = Some(lowbatt::parse_percent(&v).unwrap_or_else(|| usage(&format!("--park-below {v} (a whole number, 1 to 50)")))),
            "--source" => match v.split_once('=') {
                Some((name, addr)) if !name.is_empty() => sources.push((name.to_string(), addr.to_string())),
                _ => usage(&format!("--source {v}")),
            },
            _ => usage(&a),
        }
    }
    let listen = loopback(&listen, "--listen");
    let stock = loopback(&stock, "--stock");
    // A classification this daemon cannot trust stops it: the front then routes everything to stock.
    let cls = match classification::load(&cls_path) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            eprintln!("freestar-system: classification unusable, not starting: {e}");
            std::process::exit(1);
        }
    };
    // Started before seeding, which can wait minutes for the stock imager: the battery matters most when stock is down.
    // One port for the whole unit: our own series plus whatever the imaging daemons serve on loopback.
    if metrics.is_some() {
        if sources.is_empty() {
            sources = DEFAULT_SOURCES.iter().map(|(n, a)| (n.to_string(), a.to_string())).collect();
        }
        let sources: Vec<(String, SocketAddr)> = sources.iter().map(|(n, a)| (n.clone(), loopback(a, "--source"))).collect();
        let registry = freestar_telemetry::Registry::new();
        if freestar_telemetry::aggregate::serve_aggregated_or_warn(registry.clone(), metrics.as_deref(), "freestar-system", "system", sources).is_some() {
            freestar_telemetry::power::spawn(registry, power_root.clone(), POWER_EVERY);
        }
    }
    let state = Arc::new(Mutex::new(State::load(&state_path)));
    let client = StockClient::new(stock, STOCK_TIMEOUT);
    // Opt-in (--park-below): started before seeding like the metrics, because the battery matters most when stock is not answering.
    if let Some(percent) = park_below {
        let (client, root) = (client.clone(), power_root.clone());
        std::thread::spawn(move || {
            let mut guard = lowbatt::Guard::new(percent);
            loop {
                lowbatt::tick(&mut guard, &root, &mut || park(&client, percent));
                std::thread::sleep(POWER_EVERY);
            }
        });
        eprintln!("freestar-system: parking the scope once the battery is at or below {percent}% and not charging");
    }
    let ctx = Arc::new(Ctx { state: state.clone(), stock: client.clone(), events: Broadcaster::new() });
    // The router copies the handler table once, so every handler is registered first.
    handlers::register_all(&handlers::Paths::default(), &cls);
    let router = Arc::new(Router::from_registry(cls.clone()));
    // Bind first; until seeded, connections are closed unanswered so the front uses stock.
    let listener = bind_retry(listen);
    let ready = Arc::new(AtomicBool::new(false));
    let rd = ready.clone();
    std::thread::spawn(move || serve(listener, router, ctx, rd, Options::default()));
    eprintln!("freestar-system: listening on {listen}; seeding from the imager on {stock}");
    seed::until_seeded(&client, &cls, &state, SEED_FIRST, SEED_CAP, || {
        ready.store(true, Ordering::SeqCst);
        freestar_sdnotify::ready();
    });
    eprintln!("freestar-system: seeded; serving");
    loop {
        std::thread::park();
    }
}

/// Stock's own park. True when stock accepted it. Nothing from the reply goes in the journal.
fn park(client: &StockClient, percent: u8) -> bool {
    match client.call("scope_park", Some(&serde_json::json!({}))) {
        Ok(_) => {
            eprintln!("freestar-system: battery at or below {percent}% and not charging: scope_park accepted");
            true
        }
        Err(e) => {
            warn_once("park", &format!("battery at or below {percent}% and not charging: scope_park failed ({e}); trying again every read"));
            false
        }
    }
}

/// Only loopback addresses: this daemon is reached through the front and reaches stock on the same host.
fn loopback(addr: &str, flag: &str) -> SocketAddr {
    match addr.parse::<SocketAddr>() {
        Ok(a) if a.ip().is_loopback() => a,
        _ => {
            eprintln!("freestar-system: {flag} {addr} is not a loopback ADDR:PORT; refusing to start");
            std::process::exit(2);
        }
    }
}

fn bind_retry(addr: SocketAddr) -> TcpListener {
    // A previous instance may still hold the port for a moment; the unit's TimeoutStartSec bounds the wait.
    let addr = addr.to_string();
    let mut result = bind(&addr);
    for _ in 0..40 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        result = bind(&addr);
    }
    match result {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-system: cannot bind {addr}: {e}");
            std::process::exit(1);
        }
    }
}

fn usage(bad: &str) -> ! {
    eprintln!("freestar-system: bad argument {bad}\nusage: freestar-system [--listen 127.0.0.1:PORT] [--stock 127.0.0.1:PORT] [--classification FILE] [--state FILE] [--metrics ADDR:PORT] [--park-below PERCENT] [--power-root DIR] [--source NAME=127.0.0.1:PORT]...");
    std::process::exit(2);
}
