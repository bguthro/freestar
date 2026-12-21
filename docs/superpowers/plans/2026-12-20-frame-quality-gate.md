# Frame quality gate Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (inline; the owner has not asked for subagents).

**Goal:** frames judged bad are kept out of the live stack and saved only when the app's `save_discrete_frame` flag is on.

**Architecture:** `freestar_solver::extract::frame_quality` measures a frame; `imaging::gate::Gate` judges it; `LiveStack::screen` applies it; `StackService` gets two injected closures (`with_quality`, `with_save_flags`) bound in `bin/stackd.rs`.

**Tech Stack:** Rust (`daemons/solver`, `daemons/imaging`), armv7 cross-build by `os/build.sh`.

**Spec:** `docs/superpowers/specs/2026-12-20-frame-quality-gate-design.md`

## Global Constraints

- `cargo test` (imaging stackd tests with `-- --test-threads=1`) and `cargo clippy --all-targets -- -D warnings` clean per crate before each commit.
- Watch each test fail first. No site coordinates, no request or reply bodies in logs.
- Do not edit tracked files while `os/build.sh` runs. Trailers on every commit: `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` and `Claude-Session: https://claude.ai/code/session_01VrJF2a5M6Dz6KMnH993mMy`.
- Constants: `WARMUP` 5, `MIN_STAR_SHARE` 0.5, `MAX_SPREAD` 1.5.

## Review Focus

- A warm-up with 0 stars (median 0) must not divide by zero or reject everything: width and elongation checks are skipped when their median is 0.
- A sparse field (few stars, all frames alike) must pass: the star check is relative to the frames before it.
- A rejected frame must not enter the history, become the reference, or count as stacked.
- Flags unreadable: save every frame (today's behaviour). Stock defaults (`all` false, `ok` true): a failed frame is not saved.
- Slowly worsening seeing passes (the median follows it); a sudden step does not.

### Task 1: measure a frame

**Files:** Modify `daemons/solver/src/extract.rs` (+ its `tests`).
**Interfaces:** Produces `#[derive(Debug, Clone, Copy, PartialEq)] pub struct Quality { pub stars: usize, pub width: f64, pub elongation: f64 }` and `pub fn frame_quality(frame: &Frame, max_stars: usize) -> Quality`: stars = count from the same extraction as `extract_stars` on `bin_bayer(frame)`; width = median of `sqrt(m2_xx + m2_yy)`; elongation = median of `sqrt(l1 / l2)` from the eigenvalues of `[[m2_xx, m2_xy], [m2_xy, m2_yy]]` (>= 1); width and elongation 0.0 when stars is 0.
- [ ] Failing tests with the file's existing synthetic-frame helpers: `a_round_star_field_measures_round`, `a_trailed_star_field_is_more_elongated_and_wider`, `an_empty_frame_has_no_stars_and_zeroes`.
- [ ] Run `cargo test -p freestar-solver --lib extract` (from `daemons/solver`): FAIL (no `frame_quality`). Implement. PASS. Clippy. Commit `solver: frame_quality`.

### Task 2: the judge

**Files:** Create `daemons/imaging/src/gate.rs`; add `pub mod gate;` in `daemons/imaging/src/lib.rs`.
**Interfaces:** Consumes `freestar_solver::extract::Quality`. Produces `pub const WARMUP: usize = 5; pub const MIN_STAR_SHARE: f64 = 0.5; pub const MAX_SPREAD: f64 = 1.5; #[derive(Default, Clone)] pub struct Gate` with `pub fn judge(&mut self, q: Quality) -> bool` (true: accept; pushes `q` to history; a rejected frame is not pushed) and `pub fn reset(&mut self)`.
- [ ] Failing tests: `the_first_five_frames_always_pass`, `a_frame_with_under_half_the_median_stars_is_rejected`, `a_frame_wider_or_more_elongated_than_one_and_a_half_times_the_median_is_rejected`, `a_rejected_frame_is_not_in_the_history` (after a rejection, the next frame is judged against the same medians), `no_stars_in_the_warmup_does_not_reject_or_divide_by_zero`, `a_sparse_steady_field_passes`, `reset_starts_the_warmup_again`.
- [ ] Run `cargo test --lib gate` (from `daemons/imaging`): FAIL. Implement (medians of the history's three fields). PASS. Commit `imaging: the frame quality gate`.

### Task 3: apply it in the live stack

**Files:** Modify `daemons/imaging/src/live.rs`, `daemons/imaging/src/metrics.rs`.
**Interfaces:** Consumes `Gate`. Produces `LiveStack::screen(&mut self, q: Quality) -> Option<Outcome>` (`Some(Outcome::Dropped("poor_quality"))` and `dropped += 1` when the gate rejects, else `None`); `reset()` also resets the gate; `"poor_quality"` is one of `REASONS`, `reason_label("poor_quality") == "poor_quality"`.
- [ ] Failing tests: `a_screened_out_frame_is_dropped_and_counted_and_not_stacked`, `a_poor_frame_never_becomes_the_reference`, and `reason_label` gains `poor_quality`.
- [ ] Run `cargo test --lib live metrics`: FAIL. Implement. PASS. Commit `imaging: LiveStack::screen`.

### Task 4: use it in the stack daemon, and the save rule

**Files:** Modify `daemons/imaging/src/stackd.rs`; tests in `daemons/imaging/tests/stackd.rs`.
**Interfaces:** Consumes `LiveStack::screen`. Produces `StackService::with_quality(impl Fn(&Frame) -> Quality + Send + Sync + 'static) -> StackService` and `StackService::with_save_flags(impl Fn() -> Option<SaveFlags> + Send + Sync + 'static) -> StackService` with `pub struct SaveFlags { pub all: bool, pub ok: bool }`. In the frame loop: when a quality closure is set, `screen` runs before `solve`/`add` (a screened-out frame skips the solve); the sub-frame is written after the outcome is known, by the rule in the spec (no flags closure, or `None`: save every frame). `Stack` events carry `dropped_reason: "poor_quality"` and `frame_errcode` 263 as for other drops.
- [ ] Failing tests (fake quality closure returning a scripted sequence, fake source as the existing tests use): `a_poor_quality_frame_is_not_stacked_and_is_reported_dropped`, `a_failed_frame_is_saved_only_with_save_discrete_frame_on`, `a_stacked_frame_is_saved_with_either_flag_and_not_with_both_off`, `unreadable_flags_save_every_frame`.
- [ ] Run `cargo test --test stackd -- --test-threads=1 <names>`: FAIL. Implement. Whole imaging suite PASS, clippy clean. Commit `imaging: screen frames by quality; save by the stack flags`.

### Task 5: wire the binary

**Files:** Modify `daemons/imaging/src/bin/stackd.rs` (+ its tests beside `capture_mode`'s).
**Interfaces:** Produces `fn save_flags(addr: &str, timeout: Duration) -> Option<SaveFlags>` reading stock `get_setting` `stack.save_discrete_frame` and `stack.save_discrete_ok_frame` (both must be booleans, else `None`), and binds `.with_quality(|f| freestar_solver::extract::frame_quality(f, 100))` and `.with_save_flags(|| save_flags("127.0.0.1:4700", Duration::from_secs(2)))`.
- [ ] Failing tests with `fake_stock`: `save_flags_reads_both_booleans_from_the_stack_block`, `save_flags_is_none_when_a_flag_is_missing_or_stock_is_down`. FAIL, implement, PASS, clippy. Commit.

### Task 6: docs, release, sky

- [ ] Update `daemons/imaging/README.md` and the imaging row of `daemons/README.md` (poor_quality drops, the save rule, the constants), `docs/research/deferred.md` (thresholds are a guess until seen on the sky; second extraction per frame; `set_stack_setting` not handled because stock has no such method), `docs/STATUS.md` if a stage row changes. Check each claim against the code.
- [ ] Build (`os/build.sh out/p2 out/os`, log in `.superpowers/sdd/`), package with `out/p3i/zImage`, verify, park, install, reopen to horizon. On the sky: a 20-frame stack with a hand over the front (or cloud) mid-run drops those frames; with `save_discrete_frame` on the sub-folder holds them; record in `docs/validation/` and `docs/unit-status.md`.
