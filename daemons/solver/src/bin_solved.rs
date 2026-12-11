// SPDX-License-Identifier: GPL-3.0-or-later
//! `freestar-solved [--listen ADDR:PORT] [--tiles DIR] [--root DIR]...`
//!
//! The plate solver as a resident service: the same solver as `freestar-solve`, with the loaded tile kept between
//! requests. One JSON request per line in, one JSON reply per line out (`freestar_solver::serve`). Read-only.

use std::net::TcpListener;
use std::path::PathBuf;
use std::process::ExitCode;

use freestar_solver::serve::serve;
use freestar_solver::solve::{RunOptions, Solver};

const USAGE: &str = "usage: freestar-solved [--listen ADDR:PORT] [--tiles DIR] [--root DIR]...";
const DEFAULT_LISTEN: &str = "127.0.0.1:4750";
/// Where the stock imager saves frames, and the owner's home.
const DEFAULT_ROOTS: [&str; 2] = ["/boot/Image/MyWorks", "/home/pi"];

fn main() -> ExitCode {
    let mut listen = DEFAULT_LISTEN.to_string();
    let mut opts = RunOptions::default();
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next();
        let ok = match a.as_str() {
            "--listen" => value().map(|v| listen = v).is_some(),
            "--tiles" => value().map(|v| opts.tiles_dir = PathBuf::from(v)).is_some(),
            "--root" => value().map(|v| roots.push(PathBuf::from(v))).is_some(),
            _ => false,
        };
        if !ok {
            eprintln!("freestar-solved: bad argument {a}\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    if roots.is_empty() {
        roots = DEFAULT_ROOTS.iter().map(PathBuf::from).collect();
    }
    let solver = match Solver::new(&opts.tiles_dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("freestar-solved: {}: {e}", opts.tiles_dir.display());
            return ExitCode::from(2);
        }
    };
    let listener = match TcpListener::bind(&listen) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-solved: {listen}: {e}");
            return ExitCode::from(2);
        }
    };
    eprintln!("freestar-solved: listening on {listen}, tiles {}", opts.tiles_dir.display());
    freestar_sdnotify::ready();
    serve(listener, solver, opts, roots);
    ExitCode::SUCCESS
}
