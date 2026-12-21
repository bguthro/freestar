# Astrometry fallback Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans (inline).

**Goal:** solve a hinted frame with stock's `solve-field` when our solver has no tile.
**Architecture:** new `astrometry.rs` in the solver crate; `solve_frame` falls back to it on `no_tile`; stackd enables it.
**Tech Stack:** Rust, std `Command`, stock's astrometry.net under `/run/freestar/stock-world`.
**Spec:** `docs/superpowers/specs/2026-12-17-astrometry-fallback-design.md`

## Global Constraints
- No coordinates in logs. Nothing from stock's root is copied or committed. `cargo clippy --all-targets -- -D warnings` clean.

## Review Focus
- `solve-field` missing, hanging, or printing no solution: the frame fails with a reason, never hangs the goto.
- Scratch files removed on every path.

### Task 1: the module
**Files:** Create `daemons/solver/src/astrometry.rs`, `astrometry_tests.rs`; modify `lib.rs`.
**Interfaces:** Produces `pub struct Astrometry{root: PathBuf, chroot: bool}`; `pub fn solve(a:&Astrometry, stars:&[(f64,f64)], size:(u32,u32), hint:(f64,f64), scale_arcsec_px:f64) -> Result<(f64,f64,f64), &'static str>` (ra, dec, roll).
- [ ] Test: a fake `<root>/usr/bin/solve-field` script prints `Field center: (RA,Dec) = (10.5, 41.25) deg.` and `Field rotation angle: up is 12.5 degrees E of N`; `solve` returns those; the xyls it was given has the right star count (script copies its input path argument); scratch removed.
- [ ] Tests: script prints nothing useful -> `Err("no_match")`; script missing -> `Err("no_tile")`; script sleeps past the limit -> `Err("no_match")` within limit (limit injectable for the test).
- [ ] Implement, run, commit.

### Task 2: fallback in `solve_frame`, stackd wiring
**Files:** `daemons/solver/src/solve.rs` (RunOptions.astrometry, fallback), `daemons/imaging/src/bin/stackd.rs`.
- [ ] Test: with no tile and a fake `solve-field`, `solve_frame` returns Solved at the fake's center; with a tile present the fake is not called; with `astrometry: None` it is `no_tile` as before.
- [ ] Implement; wire stackd (`Some` when `/run/freestar/stock-world` exists); full `cargo test` and clippy in solver and imaging; commit.

### Task 3: on the unit
- [ ] Release, install, time a real solve of a saved frame with `solve_frame` through stackd; record in `docs/validation/solver-on-unit.md`; update STATUS and `deferred.md`.
