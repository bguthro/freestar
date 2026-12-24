// SPDX-License-Identifier: GPL-3.0-or-later
//! `freestar-stack --out DIR [--dark FILE] [--flat FILE [--bias FILE]] [--tiles DIR] [--hint RA,DEC] [--kappa F] [--no-gradient] [--no-sharpen] [--crop] [--progress] [--debayer bilinear|mhc] FRAME...`
//!
//! Stacks saved Seestar sub-frames into stock's file shape and prints one JSON line. Exit 0 on a written stack, 1 when
//! nothing could be stacked or the run was refused, 2 on a usage error or an unreadable tile index.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use freestar_imaging::calibrate::Mosaic;
use freestar_imaging::debayer::Method;
use freestar_imaging::error::StackError;
use freestar_imaging::fits;
use freestar_imaging::background::{subtract_gradient, trim_uncovered};
use freestar_imaging::pipeline::stack_with_cover;
use freestar_imaging::register::Pose;
use freestar_solver::fits::read_frame;
use freestar_solver::solve::{RunOptions, SolveReport, Solver};

const USAGE: &str = "usage: freestar-stack --out DIR [--dark FILE] [--flat FILE [--bias FILE]] [--tiles DIR] [--hint RA,DEC] [--kappa F] [--no-gradient] [--no-sharpen] [--crop] [--progress] [--debayer bilinear|mhc] FRAME...";
const DEFAULT_KAPPA: f32 = 3.5;
/// With `--crop`: a pixel must be in at least half the frames, and an edge row or column at least 98% such pixels.
const CROP_COVER: f32 = 0.5;
const CROP_EDGE: f32 = 0.98;

#[derive(Debug, PartialEq)]
struct Args {
    out: PathBuf,
    dark: Option<PathBuf>,
    /// A master flat every frame is divided by, and the master bias subtracted from it first.
    flat: Option<PathBuf>,
    bias: Option<PathBuf>,
    opts: RunOptions,
    kappa: f32,
    gradient: bool,
    sharpen: bool,
    crop: bool,
    /// A line per frame on stderr as the run goes.
    progress: bool,
    method: Method,
    frames: Vec<PathBuf>,
}

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Run(Box<Args>),
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut opts = RunOptions::default();
    let (mut out, mut dark, mut kappa, mut frames) = (None, None, DEFAULT_KAPPA, Vec::new());
    let (mut flat, mut bias, mut progress) = (None, None, false);
    let (mut gradient, mut sharpen, mut crop, mut method) = (true, true, false, Method::Bilinear);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--out" => out = Some(PathBuf::from(value("--out")?)),
            "--dark" => dark = Some(PathBuf::from(value("--dark")?)),
            "--flat" => flat = Some(PathBuf::from(value("--flat")?)),
            "--bias" => bias = Some(PathBuf::from(value("--bias")?)),
            "--tiles" => opts.tiles_dir = PathBuf::from(value("--tiles")?),
            "--hint" => opts.hint = Some(parse_hint(&value("--hint")?)?),
            "--no-gradient" => gradient = false,
            "--no-sharpen" => sharpen = false,
            "--crop" => crop = true,
            "--progress" => progress = true,
            "--debayer" => {
                method = match value("--debayer")?.as_str() {
                    "bilinear" => Method::Bilinear,
                    "mhc" => Method::Mhc,
                    _ => return Err("--debayer needs bilinear or mhc".into()),
                }
            }
            "--kappa" => {
                kappa = value("--kappa")?.parse().ok().filter(|k: &f32| *k >= 1.0 && *k <= 20.0).ok_or("--kappa needs a number from 1 to 20")?;
            }
            "--" => frames.extend(args.by_ref().map(PathBuf::from)),
            a if a.starts_with('-') && a.len() > 1 => return Err(format!("unknown option {a}")),
            _ => frames.push(PathBuf::from(arg)),
        }
    }
    let out = out.ok_or("--out is required")?;
    if out.components().any(|c| c == std::path::Component::ParentDir) {
        return Err("--out must not contain ..".into());
    }
    if frames.is_empty() {
        return Err("no frames given".into());
    }
    if bias.is_some() && flat.is_none() {
        return Err("--bias needs --flat".into());
    }
    Ok(Command::Run(Box::new(Args { out, dark, flat, bias, opts, kappa, gradient, sharpen, crop, progress, method, frames })))
}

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

fn fail(reason: &str) -> ExitCode {
    println!("{}", serde_json::json!({ "ok": false, "reason": reason }));
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(Command::Run(a)) => a,
        Ok(Command::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("freestar-stack: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let mut solver = match Solver::new(&args.opts.tiles_dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("freestar-stack: {}: {e}", args.opts.tiles_dir.display());
            return ExitCode::from(2);
        }
    };
    let dark = match &args.dark {
        None => None,
        Some(p) => match read_frame(p) {
            Ok(f) => Some(Mosaic { width: f.width, height: f.height, data: f.pixels }),
            Err(_) => return fail(StackError::BadFits.reason()),
        },
    };
    let mosaic = |p: &PathBuf| read_frame(p).map(|f| Mosaic { width: f.width, height: f.height, data: f.pixels }).map_err(|_| StackError::BadFits);
    let flat = match &args.flat {
        None => None,
        Some(p) => {
            let gain = mosaic(p).and_then(|flat| {
                let bias = args.bias.as_ref().map(mosaic).transpose()?;
                freestar_imaging::calibrate::flat_gain(&flat, bias.as_ref())
            });
            match gain {
                Ok(g) => Some(g),
                Err(e) => return fail(e.reason()),
            }
        }
    };
    let started = Instant::now();
    // how many frames have solved so far, for the progress line (the solver's closure counts, the reader's prints)
    let solved = std::cell::Cell::new(0u32);
    let inputs = args.frames.iter().enumerate().map(|(i, p)| {
        if args.progress {
            eprintln!("freestar-stack: frame {} of {}, {} solved", i + 1, args.frames.len(), solved.get());
        }
        (p.display().to_string(), read_frame(p).map_err(|_| StackError::BadFits.reason()))
    });
    let result = stack_with_cover(
        inputs,
        dark.as_ref(),
        flat,
        |frame| match solver.solve_frame(frame, &args.opts) {
            SolveReport::Solved(s) => {
                solved.set(solved.get() + 1);
                Ok(Pose::from(&s))
            }
            SolveReport::Failed(f) => Err(f.reason),
        },
        args.kappa,
        if args.crop { CROP_COVER } else { 0.0 },
        args.method,
        args.sharpen,
    );
    let mut stacked = match result {
        Ok(s) => s,
        Err(e) => return fail(e.reason()),
    };
    if args.gradient {
        subtract_gradient(&mut stacked.image);
    }
    if args.crop {
        match trim_uncovered(&stacked.image, CROP_EDGE) {
            Some(img) => stacked.image = img,
            None => return fail(StackError::NoFrames.reason()),
        }
    }
    let name = file_name(&args.frames[0], stacked.stacked);
    if std::fs::create_dir_all(&args.out).is_err() {
        return fail(StackError::WriteFailed.reason());
    }
    let path = args.out.join(&name);
    if let Err(e) = fits::write_new(&path, &fits::to_bytes(&stacked.image, &stacked.meta)) {
        return fail(e.reason());
    }
    let skipped: Vec<_> = stacked.skipped.iter().map(|s| serde_json::json!({ "file": s.file, "reason": s.reason })).collect();
    println!(
        "{}",
        serde_json::json!({
            "ok": true,
            "file": path.display().to_string(),
            "stacked": stacked.stacked,
            "rejected_px": stacked.counts.rejected,
            "skipped": skipped,
            "t_ms": started.elapsed().as_secs_f64() * 1000.0,
        })
    );
    ExitCode::SUCCESS
}

/// `Stacked_<n>_<first frame's name without its Light_ prefix and extension>.fit`.
fn file_name(first: &Path, n: u32) -> String {
    let stem = first.file_stem().and_then(|s| s.to_str()).unwrap_or("frame");
    let stem = stem.strip_prefix("Light_").unwrap_or(stem);
    format!("Stacked_{n}_{stem}.fit")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(a: &[&str]) -> Result<Command, String> {
        parse_args(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn a_full_command_line_parses() {
        let Ok(Command::Run(a)) = parse(&["--out", "o", "--dark", "d.fit", "--kappa", "2.5", "--hint", "10,-5", "a.fit", "b.fit"]) else {
            panic!("did not parse")
        };
        assert_eq!((a.out, a.dark, a.kappa, a.frames.len()), (PathBuf::from("o"), Some(PathBuf::from("d.fit")), 2.5, 2));
        assert_eq!(a.opts.hint, Some((10.0, -5.0)));
    }

    #[test]
    fn gradient_is_on_by_default_and_crop_is_off() {
        let Ok(Command::Run(a)) = parse(&["--out", "o", "a.fit"]) else { panic!() };
        assert!((a.gradient, a.crop) == (true, false));
        let Ok(Command::Run(b)) = parse(&["--out", "o", "--no-gradient", "--crop", "a.fit"]) else { panic!() };
        assert!((b.gradient, b.crop) == (false, true));
        assert!(a.sharpen && !parse_sharp(&["--out", "o", "--no-sharpen", "a.fit"]));
    }

    fn parse_sharp(a: &[&str]) -> bool {
        let Ok(Command::Run(r)) = parse(a) else { panic!() };
        r.sharpen
    }

    #[test]
    fn a_flat_and_its_bias_parse_and_a_bias_alone_is_a_usage_error() {
        let Ok(Command::Run(a)) = parse(&["--out", "o", "--flat", "f.fit", "--bias", "b.fit", "a.fit"]) else { panic!("did not parse") };
        assert_eq!((a.flat, a.bias), (Some(PathBuf::from("f.fit")), Some(PathBuf::from("b.fit"))));
        let Ok(Command::Run(a)) = parse(&["--out", "o", "a.fit"]) else { panic!() };
        assert_eq!((a.flat, a.bias), (None, None));
        assert!(parse(&["--out", "o", "--bias", "b.fit", "a.fit"]).is_err(), "the bias is only used to make the flat's gain map");
    }

    #[test]
    fn usage_errors() {
        assert!(parse(&["a.fit"]).is_err(), "--out is required");
        assert!(parse(&["--out", "o"]).is_err(), "no frames");
        assert!(parse(&["--out", "../o", "a.fit"]).is_err(), "no ..");
        assert!(parse(&["--out", "o", "--kappa", "0.5", "a.fit"]).is_err());
        assert!(parse(&["--out", "o", "--bogus", "a.fit"]).is_err());
        assert_eq!(parse(&["-h"]), Ok(Command::Help));
    }

    #[test]
    fn the_output_name_keeps_the_first_frames_stamp() {
        let n = file_name(Path::new("/x/Light_Unknown_10.0s_IRCUT_20261208-211825.fit"), 7);
        assert_eq!(n, "Stacked_7_Unknown_10.0s_IRCUT_20261208-211825.fit");
    }
}
