# The guider sets the mount's azimuth when it is synced: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** `scope_sync` in the guider sends `:SZ%03d#` with the true azimuth, worked out from the solved RA/Dec, when the mount's azimuth is more than 2 degrees off.

**Architecture:** one new function in `freestar-sun` (`horizontal`), one pure decision function and one step before the existing `:Sr :Sd :CM#` in the guider's `scope_sync`. The front is unchanged.

**Tech Stack:** Rust (`daemons/sun`, `daemons/guider`), host tests with the scripted fake mount.

**Spec:** `docs/superpowers/specs/2026-12-21-guider-azimuth-from-sync-design.md`

## Global Constraints

- The observing site never goes in the repo, logs or tests: tests use the made-up site `(0.0, -40.0)` (latitude 0, longitude 40 west) and the time `1_774_017_960.0`, where the local sidereal time is about 0 h.
- The journal line gives only the size of the correction in whole degrees, never a coordinate.
- Azimuth is degrees from north through east, the convention of the mount's `:GZ#`.
- The existing `scope_sync` tests (no site, so no azimuth step) must pass unchanged.
- Per crate: `cargo test` and `cargo clippy --all-targets -- -D warnings` clean. No apostrophes in `os/build.sh` comments. American spelling.
- Do not edit tracked files while `os/build.sh` runs. A release comes from a clean committed tree.

## Review Focus

- A sync whose solve was wrong now moves the azimuth: a sync under 2 degrees of azimuth error never sends `:SZ` (test in Task 2).
- A pose within 10 degrees of the zenith never sends `:SZ` (Task 2).
- A refused `:SZ` must not stop the sync (Task 2).

---

### Task 1: `freestar_sun::horizontal`

**Files:**
- Modify: `daemons/sun/src/lib.rs`

**Interfaces:**
- Produces: `pub fn horizontal(unix_secs: f64, lat_deg: f64, lon_deg: f64, ra_hours: f64, dec_deg: f64) -> (f64, f64)`: altitude and azimuth in degrees, azimuth 0 to 360 from north through east, no refraction, RA of date, mean sidereal time.

- [ ] **Step 1: Write the failing tests** in the `tests` module: (a) at latitude 0, longitude -40, time 1_774_017_960.0, RA 21 h, Dec 0 gives altitude 45 and azimuth 270, each within 0.5 degree; (b) RA = `sidereal_hours(t, -40.0)`, Dec 10, latitude 40 gives azimuth 180 (within 0.5) and altitude 60; (c) RA = `sidereal_hours - 6`, Dec 0, latitude 0 gives azimuth 90 and altitude near 0; (d) the altitude equals `altitude()` for the Sun's own RA/Dec (`position`, RA in hours = degrees / 15).
- [ ] **Step 2: Run** `cd daemons/sun && cargo test` . Expected: FAIL, `horizontal` not found.
- [ ] **Step 3: Implement** `horizontal` with the same sidereal-time expression as `altitude`. Hour angle `ha = (lst - ra) * 15` degrees; `alt = asin(sin dec sin lat + cos dec cos lat cos ha)`; `az = atan2(-cos dec sin ha, sin dec cos lat - cos dec sin lat cos ha)` normalized to 0..360. Doc comment: azimuth from north through east.
- [ ] **Step 4: Run** `cargo test` and `cargo clippy --all-targets -- -D warnings` in `daemons/sun`. Expected: PASS, clean.
- [ ] **Step 5: Commit** `sun: horizontal (altitude and azimuth of an RA/Dec at a site)`.

### Task 2: the azimuth step in the guider's `scope_sync`

**Files:**
- Modify: `daemons/guider/src/methods.rs` (the `scope_sync` arm and one new function)
- Test: `daemons/guider/src/methods_tests.rs`

**Interfaces:**
- Consumes: `freestar_sun::horizontal` (Task 1); `Mount::horiz_coord`-style reads (`m.status()`, `m.one(":GZ#")` via `parse_dms`), `self.site`, `self.now`.
- Produces: `fn azimuth_to_send(true_az: f64, mount_az: f64) -> Option<u16>`: `None` if the wrapped difference (-180..180) is under 2.0 degrees in size, else `Some(round(true_az) mod 360)`.

- [ ] **Step 1: Write the failing tests** in `methods_tests.rs` (scripted mount helper `scripted`, site `with_site(Some((0.0, -40.0)))`, `with_time(1_774_017_960.0)`; target RA 21 h, Dec 0, whose true azimuth is 270 and altitude 45):
  - `azimuth_to_send`: (270, 100) is `Some(270)`; (1, 359) is `None` (2 degrees wraps, under the threshold is exclusive of exactly 2.0: use (1.0, 359.5) for `None` and (1.0, 357.0) for `Some(1)`); (359.6, 0.0) is `Some(0)`.
  - `sync_sets_the_azimuth_first_when_the_mount_is_far_off`: script `:GU#` `NhZ018101221#`, `:GZ#` `100*00:00#`, `:SZ270#` `1`, `:Sr21:00:00#` `1`, `:Sd+00*00'00#` `1`, `:CM#` `N/A#`; result `"0"`; log equals `[:GU#, :GZ#, :SZ270#, :Sr21:00:00#, :Sd+00*00'00#, :CM#]`.
  - `sync_leaves_the_azimuth_alone_when_it_is_within_two_degrees`: `:GZ#` `270*30:00#`; log has no `:SZ`.
  - `sync_near_the_zenith_reads_nothing_and_sends_no_azimuth`: RA 0 h, Dec 5 (altitude 85); log is only `:Sr`, `:Sd`, `:CM#`.
  - `sync_in_eq_mode_sends_no_azimuth`: `:GU#` `NhGW018101221#`; log is `:GU#` then the sync, no `:GZ#`.
  - `a_refused_azimuth_does_not_stop_the_sync`: `:SZ270#` answers `0`; result `"0"`, the log still ends with `:CM#`.
  - existing `scope_sync` tests unchanged (no site).
- [ ] **Step 2: Run** `cd daemons/guider && cargo test sync -- --test-threads=1`. Expected: the new tests FAIL (log lacks `:SZ270#`; `azimuth_to_send` missing).
- [ ] **Step 3: Implement** `azimuth_to_send` and the step: after the parameter check in `scope_sync`, if `self.site` is `Some((lat, lon))`: `(alt, az) = freestar_sun::horizontal((self.now)(), lat, lon, ra, dec)`; if `alt < 80.0` and `m.status()` contains `Z` and not `G`, read `:GZ#` with `parse_dms`; if `azimuth_to_send` gives `Some(v)`, `m.ack(&format!(":SZ{v:03}#"))`; on `Ok(b'1')` write one `eprintln` line via `crate::warn_once`-free path (log each time: `freestar-guider: azimuth set, was N degrees off`, N whole degrees); on anything else `warn_once("sz-refused", ...)` and carry on. Any read error (`:GU#`, `:GZ#`) skips the step silently. The step takes the `motion` lock as `scope_goto` does is NOT needed (sync does not today); keep it as the arm does.
- [ ] **Step 4: Run** `cargo test -- --test-threads=1` and `cargo clippy --all-targets -- -D warnings` in `daemons/guider`. Expected: all pass, clean.
- [ ] **Step 5: Commit** `guider: scope_sync sets the mount's azimuth (:SZ) when it is off by 2 degrees or more`.

### Task 3: docs

**Files:**
- Modify: `daemons/guider/README.md` (the `scope_sync` description, and the line saying no `:SZ#` is sent), `daemons/README.md` if the guider row says so, `docs/validation/guider-reference.md` (the note that the goto wrote no `:SZ#`), `docs/research/deferred.md` (the `:SZ` row), `docs/validation/night-2026-12-21.md` (what is still to prove on the unit).

- [ ] **Step 1:** Edit each file; check every claim against the code. The README states: in alt-az mode, with a site, more than 2 degrees off, not within 10 degrees of the zenith (altitude 80), `:SZ` before the sync; a refused `:SZ` is logged once and the sync goes on.
- [ ] **Step 2: Run** `cd tools && uv run pytest -q` (wiring tests). Expected: PASS.
- [ ] **Step 3: Commit** `docs: the guider sets the azimuth at a sync`.

### Task 4: release, install, test on the scope

Standing permission: build, install and test one release; park before the upload.

- [ ] **Step 1:** `git status --short` empty; `os/build.sh out/p2 out/os` in the background to `.superpowers/sdd/build-az.log`; wait for `wrote /out/root-`.
- [ ] **Step 2:** package with `out/p3i/zImage`, `freestar-release verify`; park; `os/update/freestar-upload`; wait for `current:`; `handover.sh status`, `test_connection`, wheel 1, focuser 1563; `spec_shapes control` and `guider`.
- [ ] **Step 3:** on the sky if the sky is clear: reboot, open the arm, a star goto needing the whole-sky recovery, then a tracking-trail test (tracking on, 3 s frames, round stars) and the Moon button, with no hand-sent `:SZ`. Otherwise indoors: confirm the journal line appears on a sync from a deliberately far-off pose.
- [ ] **Step 4:** record the result in `docs/validation/night-2026-12-21.md`, `docs/unit-status.md` (release row), close the deferred row, commit and push.
