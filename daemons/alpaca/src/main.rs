// SPDX-License-Identifier: GPL-3.0-or-later
//! `freestar-alpaca [--config FILE] [--control SOCKET] [--http ADDR:PORT] [--discovery ADDR:PORT]`
use freestar_alpaca::camera::Camera;
use freestar_alpaca::config::Store;
use freestar_alpaca::focuser::Focuser;
use freestar_alpaca::guider::Guider;
use freestar_alpaca::server::{Device, Service};
use freestar_alpaca::switch::Switch;
use freestar_alpaca::telescope::Telescope;
use freestar_alpaca::wheel::Wheel;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

fn main() -> ExitCode {
    let mut config = PathBuf::from("/home/pi/freestar/alpaca.json");
    let mut control = PathBuf::from("/run/freestar-alpaca/alpaca.sock");
    let (mut http, mut discovery) = ("0.0.0.0:11111".to_string(), "0.0.0.0:32227".to_string());
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let Some(v) = args.next() else {
            eprintln!("freestar-alpaca: {a} needs a value");
            return ExitCode::from(2);
        };
        match a.as_str() {
            "--config" => config = v.into(),
            "--control" => control = v.into(),
            "--http" => http = v,
            "--discovery" => discovery = v,
            _ => {
                eprintln!("freestar-alpaca: unknown option {a}");
                return ExitCode::from(2);
            }
        }
    }
    let (Ok(http), Ok(discovery)) = (http.parse(), discovery.parse()) else {
        eprintln!("freestar-alpaca: bad address");
        return ExitCode::from(2);
    };
    let store = Arc::new(Store::load(&config));
    let telescope = Telescope::new(std::net::SocketAddr::from(([127, 0, 0, 1], 4400)), store.clone());
    // the stock imager's loopback port: the dew heater and the sensor temperature are still its own
    let stock = std::net::SocketAddr::from(([127, 0, 0, 1], 4700));
    let optics = PathBuf::from("/run/freestar/optics.sock");
    let devices: Vec<Arc<dyn Device>> = vec![
        Arc::new(telescope),
        Arc::new(Camera::new("/run/freestar/camera.sock".into(), optics.clone(), stock)),
        Arc::new(Focuser::new(optics.clone())),
        Arc::new(Wheel::new(optics)),
        Arc::new(Switch::new(stock)),
    ];
    let service = Service::new(store, http, discovery, devices);
    let listener = match freestar_alpaca::control::bind(&control) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-alpaca: cannot bind {}: {e}", control.display());
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = service.resume() {
        eprintln!("freestar-alpaca: cannot listen: {e}"); // tried again below; the switch still answers, and can be turned off
    }
    freestar_sdnotify::ready();
    let takeover = service.clone();
    std::thread::spawn(move || {
        // the stock imager may still be starting; after five minutes give up (a server of its own that is on keeps the port)
        let stock = Guider::imager(stock);
        for _ in 0..60 {
            if takeover.take_over(&stock) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    });
    freestar_alpaca::control::serve(&service, listener);
    ExitCode::SUCCESS
}
