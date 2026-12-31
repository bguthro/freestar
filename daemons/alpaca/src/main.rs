// SPDX-License-Identifier: GPL-3.0-or-later
//! `freestar-alpaca [--config FILE] [--control SOCKET] [--http ADDR:PORT] [--discovery ADDR:PORT]`
use freestar_alpaca::alpaca::Reply;
use freestar_alpaca::http::Request;
use freestar_alpaca::server::{Device, Service};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

/// Until the telescope is built (stage 1, task 4).
struct NoDevice;

impl Device for NoDevice {
    fn handle(&self, _member: &str, _req: &Request) -> Result<Reply, u16> {
        Err(400)
    }
    fn stop_motion(&self) {}
}

fn main() -> ExitCode {
    let mut config = PathBuf::from("/home/pi/freestar/alpaca.json");
    let mut control = PathBuf::from("/run/freestar/alpaca.sock");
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
    let service = Service::new(&config, http, discovery, Arc::new(NoDevice));
    let listener = match freestar_alpaca::control::bind(&control) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-alpaca: cannot bind {}: {e}", control.display());
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = service.resume() {
        eprintln!("freestar-alpaca: cannot listen: {e}"); // the switch still answers, and can be turned off
    }
    freestar_sdnotify::ready();
    freestar_alpaca::control::serve(&service, listener);
    ExitCode::SUCCESS
}
