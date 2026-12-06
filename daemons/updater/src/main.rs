// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_updater::install::CommandInstaller;
use freestar_updater::server::{serve, Config};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn main() {
    let mut control = 4350u16;
    let mut upload = 4361u16;
    let mut staging = PathBuf::from("/run/freestar/system/upload");
    let mut freestar = PathBuf::from("/usr/bin/freestar");
    let mut systemctl = PathBuf::from("systemctl");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let v = args.next().unwrap_or_else(|| usage(&a));
        match a.as_str() {
            "--control-port" => control = v.parse().unwrap_or_else(|_| usage(&a)),
            "--upload-port" => upload = v.parse().unwrap_or_else(|_| usage(&a)),
            "--staging" => staging = PathBuf::from(v),
            "--freestar" => freestar = PathBuf::from(v),
            "--systemctl" => systemctl = PathBuf::from(v),
            _ => usage(&a),
        }
    }
    let cfg = Config {
        control: ([0, 0, 0, 0], control).into(),
        upload: ([0, 0, 0, 0], upload).into(),
        staging,
        idle_conn: Duration::from_secs(15),
        idle_recv: Duration::from_secs(10),
    };
    match serve(cfg, Arc::new(CommandInstaller { freestar, systemctl })) {
        Ok(h) => {
            eprintln!("freestar-updater: listening on {} and {}", h.control_addr, h.upload_addr);
            loop {
                std::thread::park();
            }
        }
        Err(e) => {
            eprintln!("freestar-updater: cannot start: {e}");
            std::process::exit(1);
        }
    }
}

fn usage(bad: &str) -> ! {
    eprintln!("freestar-updater: bad argument {bad}\nusage: freestar-updater [--control-port N] [--upload-port N] [--staging DIR] [--freestar PATH] [--systemctl PATH]");
    std::process::exit(2);
}
