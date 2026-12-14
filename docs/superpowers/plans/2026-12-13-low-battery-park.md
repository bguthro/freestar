# Low-battery park Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (inline).

**Goal:** `freestar-system --park-below PERCENT` parks the scope once per low-battery episode.

**Architecture:** `daemons/system/src/lowbatt.rs` (Guard + file reader + thread), wired in `main.rs`; `night_run.py` threshold 5.

**Tech Stack:** Rust (std only), Python.

**Spec:** `docs/superpowers/specs/2026-12-13-low-battery-park-design.md`

## Global Constraints

- Opt-in; never on by default. No new listener. No bodies in the journal.
- Threshold 1 to 50 percent; re-arm at threshold + 5 or charger online. Unreadable gauge never parks.

## Review Focus

- Gauge file missing or garbled: no park, no panic.
- Charger file missing while the gauge is low: park.
- Stock down when low: retried each read, one journal line only (`warn_once`).
- Percent exactly at the threshold parks; one above does not.

### Task 1: Guard and parser (tests first)
**Files:** Create `daemons/system/src/lowbatt.rs`; modify `src/lib.rs`.
**Interfaces:** Produces `Guard::new(threshold: u8)`, `Guard::check(&mut self, percent: Option<f64>, online: Option<bool>) -> bool`, `Guard::parked(&mut self)`, `parse_percent(&str) -> Option<u8>`, `tick(&mut Guard, root: &Path, park: &mut dyn FnMut() -> bool)`.
- [ ] Write the tests named in the module (above/at/below, charger online, unreadable gauge, retry, re-arm, file reading, parser); run and watch them fail.
- [ ] Implement; run `cargo test -p freestar-system lowbatt`; expected: all pass.

### Task 2: Wire into the daemon
**Files:** `daemons/system/src/main.rs`; `daemons/system/tests/blackbox.rs` (one test with a fake stock and a temporary power tree).
- [ ] Test: the daemon started with `--park-below 5 --power-root TMP` and a gauge of 4 sends `scope_park` once. Run; fails.
- [ ] Add `--park-below` (usage text) and the thread; `cargo test` and `cargo clippy --all-targets -- -D warnings`.

### Task 3: night_run threshold, docs, release
- [ ] `night_run.py`: `LOW_PERCENT = 5`, `--low-percent`; update `tools/tests/test_night_run_battery.py` first.
- [ ] Docs: `docs/telemetry/README.md`, `deferred.md`, `STATUS.md`. Full test runs, commit, push.
