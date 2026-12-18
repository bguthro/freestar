// SPDX-License-Identifier: GPL-3.0-or-later
//! `freestar-solve [--tiles DIR] [--hint RA,DEC] [--annotate] [--blind] [--max-stars N] [--astrometry STOCK_ROOT] FRAME...`
//!
//! One JSON line per frame on stdout. Exit 0 if every frame solved, 1 if any did not, 2 on a usage error, a missing
//! or unreadable tile index, or a frame that is not a readable FITS file (`bad_fits`).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use freestar_solver::astrometry::Astrometry;
use freestar_solver::solve::{RunOptions, Solver};

const USAGE: &str = "usage: freestar-solve [--tiles DIR] [--hint RA,DEC] [--annotate] [--blind] [--max-stars N] [--astrometry STOCK_ROOT] FRAME...";

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Run(RunOptions, Vec<PathBuf>),
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut opts = RunOptions::default();
    let mut frames = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--tiles" => opts.tiles_dir = PathBuf::from(value("--tiles")?),
            "--hint" => opts.hint = Some(parse_hint(&value("--hint")?)?),
            "--annotate" => opts.annotate = true,
            "--blind" => opts.blind = true,
            "--astrometry" => opts.astrometry = Some(Astrometry::stock(Path::new(&value("--astrometry")?))),
            "--max-stars" => {
                let v = value("--max-stars")?;
                opts.max_stars = v.parse().ok().filter(|&n: &usize| n > 0).ok_or("--max-stars needs a positive number")?;
            }
            "--" => frames.extend(args.by_ref().map(PathBuf::from)),
            a if a.starts_with('-') && a.len() > 1 => return Err(format!("unknown option {a}")),
            _ => frames.push(PathBuf::from(arg)),
        }
    }
    if frames.is_empty() {
        return Err("no frames given".into());
    }
    Ok(Command::Run(opts, frames))
}

/// `RA,DEC` in degrees: RA in [0, 360), Dec in [-90, 90].
fn parse_hint(s: &str) -> Result<(f64, f64), String> {
    let bad = || "--hint needs RA,DEC in degrees".to_string();
    let (ra, dec) = s.split_once(',').ok_or_else(bad)?;
    let ra: f64 = ra.trim().parse().map_err(|_| bad())?;
    let dec: f64 = dec.trim().parse().map_err(|_| bad())?;
    if !(0.0..360.0).contains(&ra) || !(-90.0..=90.0).contains(&dec) {
        return Err(bad());
    }
    Ok((ra, dec))
}

fn main() -> ExitCode {
    let (opts, frames) = match parse_args(std::env::args().skip(1)) {
        Ok(Command::Run(opts, frames)) => (opts, frames),
        Ok(Command::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("freestar-solve: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let mut solver = match Solver::new(&opts.tiles_dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("freestar-solve: {}: {e}", opts.tiles_dir.display());
            return ExitCode::from(2);
        }
    };
    let (mut all_ok, mut bad_fits) = (true, false);
    for path in &frames {
        let report = solver.solve_file(path, &opts);
        println!("{}", report.to_json());
        all_ok &= report.ok();
        bad_fits |= report.reason() == Some("bad_fits");
    }
    ExitCode::from(if bad_fits {
        2
    } else if all_ok {
        0
    } else {
        1
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, String> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn defaults() {
        let Ok(Command::Run(opts, frames)) = parse(&["a.fit", "b.fit"]) else { panic!() };
        assert_eq!(opts, RunOptions::default());
        assert_eq!(opts.tiles_dir, PathBuf::from("/boot/Image/freestar/solver"));
        assert_eq!(opts.max_stars, 60);
        assert_eq!(frames, vec![PathBuf::from("a.fit"), PathBuf::from("b.fit")]);
    }

    #[test]
    fn all_options() {
        let Ok(Command::Run(opts, frames)) =
            parse(&["--tiles", "/t", "--hint", "41.5,-21.25", "--annotate", "--blind", "--max-stars", "40", "--astrometry", "/s", "x.fit"])
        else {
            panic!()
        };
        assert_eq!(opts.astrometry, Some(Astrometry::stock(Path::new("/s"))));
        assert_eq!(opts.tiles_dir, PathBuf::from("/t"));
        assert_eq!(opts.hint, Some((41.5, -21.25)));
        assert!(opts.annotate && opts.blind);
        assert_eq!(opts.max_stars, 40);
        assert_eq!(frames, vec![PathBuf::from("x.fit")]);
    }

    #[test]
    fn usage_errors() {
        assert!(parse(&[]).is_err());
        assert!(parse(&["--tiles"]).is_err());
        assert!(parse(&["--hint", "41.5", "x.fit"]).is_err());
        assert!(parse(&["--hint", "400,0", "x.fit"]).is_err());
        assert!(parse(&["--hint", "10,95", "x.fit"]).is_err());
        assert!(parse(&["--hint", "nan,0", "x.fit"]).is_err());
        assert!(parse(&["--max-stars", "0", "x.fit"]).is_err());
        assert!(parse(&["--bogus", "x.fit"]).is_err());
        assert_eq!(parse(&["--help"]), Ok(Command::Help));
    }
}
