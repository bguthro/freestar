# freestar-alpaca, stage 1: the telescope

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Our own Alpaca server with discovery, the app's switch and a telescope with `PulseGuide`, so Stellarium 26.4 drives the scope.

**Architecture:** a new daemon `daemons/alpaca` speaks Alpaca over HTTP and is a client of the guider on loopback 4400. Pulse timing lives
in the guider, next to the mount. The front hands the app's `alpaca_enable` to the daemon.

**Tech Stack:** Rust (std, `serde_json`, `freestar-sun`, `freestar-sdnotify`), no new external dependency.

**Spec:** `docs/superpowers/specs/2026-12-31-alpaca-design.md`

## Global Constraints

- Built from the public ASCOM specification (https://ascom-standards.org/api/) only; nothing from ZWO's server.
- Alpaca HTTP on TCP 11111, discovery on UDP 32227; both closed while the switch is off; off until switched on, kept across boots.
- Runs only under the camera hand-over; without it stock's switch and server behave as before.
- Coordinates are of date (`equTopocentric`). Guide rates default to 0.5 x sidereal.
- A pulse moves the mount for its own length at the guide rate, however short: never turned into a goto.
- A `MoveAxis` rate stops after 30 s of client silence.
- The site is never logged; tests use made-up sites; request and reply bodies are never logged.
- `cargo test -- --test-threads=1` and `cargo clippy --all-targets -- -D warnings` clean in each touched crate.

## Review Focus

- Two clients at once (Stellarium and N.I.N.A.): both read; a second mover gets an error, never a mixed motion.
- A refused move (Sun, below horizon, parked, clock unset): the client gets an Alpaca error with the reason, never success.
- The guider down or restarting: `NotConnected` within 5 s, no hung request.
- The switch turned off while an axis rate or pulse runs: the motion stops before the ports close.
- Junk HTTP (huge body, no `Content-Length`, slow sender, unknown member): 400 or 404, other clients unaffected.

---

### Task 1: What the mount does with a pulse (on the unit, indoors)

**Files:** Create `docs/validation/pulse-guide-on-unit.md`. Probe script stays in the scratchpad.

**Produces:** the facts Task 2 uses, each answered in the note with the readings:

1. Does `:Rg0.50#` then `:Mge3000#` move anything?
2. Tracking on, `:Rvr0.50#` `:MTe03#`: does the base move about 22" more than tracking alone, or replace tracking? Same for the arm (`:Rvd`, `n`).
3. `:Qe#` 200 ms into a move: how far did it go, and does tracking carry on?
4. While a base move runs: is a new `:Rvd` plus `:MTn` taken? Is a second `:MTe` (longer) taken?
5. Which way `e` and `n` move azimuth and altitude.

- [ ] **Step 1:** Open the arm (`scope_move_to_horizon`; standing permission for this unit), tracking on, and drive the mount through raw port 4030. The script sends `:Q#` on every exit path and ends by setting both rates to `1.00`.
- [ ] **Step 2:** Read `:GZ#` `:GA#` `:GR#` `:GD#` before and after each case, and a same-length case with no command as the tracking baseline. Repeat each twice.
- [ ] **Step 3:** Park. Write the note: each question, the readings (deltas only, no azimuth or altitude values), the answer.
- [ ] **Step 4:** Commit: `docs: what the mount does with a guide pulse`

If answer 1 is yes and it keeps tracking, Task 2 sends `:Mg` instead of timing moves; its tests below change only in the expected commands.

### Task 2: Pulse guiding in the guider

**Files:** Create `daemons/guider/src/pulse.rs`, `pulse_tests.rs`; modify `methods.rs`, `lib.rs`, `README.md`, the `daemons/README.md` row.

**Interfaces:**
- Consumes: `Mount::send_only`, `Guider::busy_now`, `Drive::active`, `freestar_sun::{horizontal, near_sun}`.
- Produces on 4400: `scope_pulse_guide {"direction":"north"|"south"|"east"|"west","ms":1..=10000,"rate":0.1..=1.0}` replies `0` at once;
  `scope_get_pulse_guiding` replies `{"ra":bool,"dec":bool}` (true until the motion of a pulse in that sky direction has ended).

Behavior (ruled after Task 1, `docs/validation/pulse-guide-on-unit.md`): each motor keeps a signed amount still to move on the sky; a new pulse
adds to it, so RA and Dec pulses run together and a second pulse the same way extends the first. Rates are sent only for a motor that is idle. Each
motion is a timed move of `ceil(seconds) + 1` as a safety net, ended by `:Qe#` / `:Qn#` at its time. Pulses need tracking on (207 otherwise).

| | motor command for a pulse of guide rate g | time |
|---|---|---|
| wedge (`G`), north / south | `:Rvd<g>#` `n` / `s` | ms |
| wedge, east | `:Rvr<1-g>#` `e` | ms |
| wedge, west | `:Rvr<2+g>#` `e` | ms |
| alt-az, both motors | `:Rv?2.00#`, direction by sign | `|delta| / (2 x sidereal)` |

In alt-az the delta per motor is `horizontal(t, lat, lon, ra + dRA, dec + dDec) - horizontal(t, lat, lon, ra, dec)`. In the wedge, opposite RA
pulses still pending replace each other (the later one wins: the two use one motor direction at different rates).

- [ ] **Step 1: Write the failing tests** (on `FakeMount`, short pulses):
  - `a_short_pulse_is_a_rate_a_move_and_a_stop`: EQ, `east` 200 ms at 0.5: log is `:Rvr0.50#`, `:MTe02#`, then `:Qe#` between 180 and 300 ms later; no `:MS#`.
  - `west_runs_the_same_way_faster`: `west` 200 ms at 0.5: `:Rvr2.50#`, `:MTe02#`, `:Qe#`.
  - `a_20ms_pulse_still_moves`: log has the `:MT` and the `:Qe#`.
  - `ra_and_dec_pulses_run_together`: `east` 500 then `north` 200: `:Qn#` comes before `:Qe#`; both flags true in between.
  - `a_second_pulse_the_same_way_extends_it`: `east` 300 twice: one `:Qe#`, at about 600 ms.
  - `alt_az_splits_north_into_both_motors`: made-up site and time; both motors at 2.00x, times within 5% of the `horizontal` difference.
  - `refused_when_not_tracking`: 207, nothing written.
  - `refused_while_another_motion_runs`: during a goto, a park or an axis rate: 207. And `scope_goto` during a pulse stops the pulse first (`:Q..` before `:Sr`).
  - `refused_near_the_sun_and_with_the_clock_unset`: 207, nothing written.
  - `refused_when_the_azimuth_motor_would_need_10_times_the_pulse` (near the zenith): 207.
  - `abort_stops_a_pulse`: `scope_abort_slew` clears both flags.
- [ ] **Step 2:** `cargo test pulse -- --test-threads=1`: FAIL (103 method not found).
- [ ] **Step 3:** Implement `pulse::Pulser { pub fn start(&self, direction: Dir4, ms: u32, rate: f64) -> Result<(), Failure>; pub fn guiding(&self) -> (bool, bool); pub fn stop(&self) }` and the two methods.
- [ ] **Step 4:** Tests and clippy clean.
- [ ] **Step 5:** Commit: `guider: pulse guiding on 4400`

### Task 3: The daemon: HTTP, discovery, management, the switch

**Files:** Create `daemons/alpaca/{Cargo.toml,README.md}`, `src/{main,lib,config,http,discovery,management,control}.rs`, tests beside each.

**Interfaces (produces):**
- `config::Config { enabled: bool, guide_rate_ra: f64, guide_rate_dec: f64 }`, saved at `/home/pi/freestar/alpaca.json` (atomic write).
- `http::Request { method, path, params: Vec<(String,String)> }` (query for GET, form body for PUT; names case-insensitive; body limit 8 KiB, read timeout 5 s, at most 16 connections).
- `alpaca::reply(value | error, client_tx) -> body` with `ClientTransactionID`, `ServerTransactionID`, `ErrorNumber`, `ErrorMessage`, `Value`; errors `NotImplemented 0x400`, `InvalidValue 0x401`, `NotConnected 0x407`, `InvalidWhileParked 0x408`, `InvalidOperation 0x40B`.
- `control` on `/run/freestar/alpaca.sock` (mode 0660, group `pi`), one JSON line each way as the optics daemon's: `get_setting` → `{"alpaca_enable":bool}`; `set_setting {"alpaca_enable":bool}` → code 0.
- Discovery: a datagram starting `alpacadiscovery1` on 32227 gets `{"AlpacaPort":11111}`.
- Management: `/management/apiversions` → `[1]`; `/management/v1/description`; `/management/v1/configureddevices` → the telescope, number 0, with a `UniqueID` made once and kept in the config.

- [ ] **Step 1: Failing tests:** `discovery_answers_only_its_own_message`, `management_lists_one_telescope`, `ports_are_closed_until_the_switch_is_on_and_after_off` (connect refused), `the_switch_survives_a_restart`, `junk_requests_get_400_and_others_are_still_served` (huge body, missing length, slow sender, unknown path → 404).
- [ ] **Step 2:** `cargo test -- --test-threads=1`: FAIL (nothing implemented).
- [ ] **Step 3:** Implement. Turning off calls a `stop_motion` hook (Task 4 fills it) before the listeners close.
- [ ] **Step 4:** Tests and clippy clean.
- [ ] **Step 5:** Commit: `alpaca: discovery, management and the switch`

### Task 4: The telescope

**Files:** Create `daemons/alpaca/src/{guider,telescope}.rs`, `telescope_tests.rs` (with a fake guider on a loopback listener).

**Interfaces:**
- Consumes: Task 3's `Request`, `reply`, errors; guider methods `scope_get_status`, `scope_get_track_state`, `scope_get_track_mode`, `scope_set_track_state`, `scope_set_track_mode`, `scope_goto`, `scope_sync`, `scope_abort_slew`, `scope_park`, `scope_move_to_horizon`, `scope_axis_rate`, `scope_get_axis_rates`, `scope_get_time`, `scope_set_time`, `scope_get_location`, `scope_set_location`, `scope_pulse_guide`, `scope_get_pulse_guiding`.
- Produces: `/api/v1/telescope/0/<member>`, `InterfaceVersion` 3 (N.I.N.A. and Stellarium use it; V4 adds nothing they need).

Fixed values: `AlignmentMode` AltAz(0) or Polar(1) from `G`; `EquatorialSystem` 1; `Slewing` = status lacks `N` or a `MoveAxis` rate is set; `AtPark` and `AtHome` = `H`; `Unpark` opens the arm; `ApertureDiameter` 0.05 m, `FocalLength` 0.25 m, `SiteElevation` 0 (settable, kept); guide rates in degrees per second, 0.1 to 1.0 x sidereal; `CanSlew`, `CanSlewAsync`, `CanSync`, `CanPark`, `CanUnpark`, `CanSetTracking`, `CanPulseGuide`, `CanSetGuideRates`, `CanMoveAxis(0|1)` true (the daemon turns tracking off while a `MoveAxis` rate runs and back on after: with it on, the mount does not move the
tracking axis as told); alt-az slews, `SetPark`, `FindHome`, pier side and refraction settings false or NotImplemented. A target slew while parked or not tracking is an error.

- [ ] **Step 1: Failing tests:**
  - `reads_come_from_the_guider_status` (RA, Dec, Alt, Az, SiderealTime, Slewing, Tracking, AtPark, AlignmentMode).
  - `slew_async_sends_scope_goto_and_returns_at_once`; `a_guider_refusal_is_an_alpaca_error_with_its_text` (207 Sun → `InvalidOperation`).
  - `parked_refuses_slew_sync_moveaxis_and_pulse` (`InvalidWhileParked`).
  - `pulse_guide_passes_direction_ms_and_the_axis_rate` (ASCOM 0 north, 1 south, 2 east, 3 west); `is_pulse_guiding_follows_the_guider`.
  - `move_axis_is_renewed_and_stops_after_30s_of_silence` (short timings in the test); `switch_off_stops_rates_and_pulses`.
  - `guider_down_is_not_connected_within_5s`.
  - `values_out_of_range_are_invalid_value` (RA 24, Dec 91, unknown axis).
- [ ] **Step 2:** `cargo test telescope -- --test-threads=1`: FAIL (404).
- [ ] **Step 3:** Implement. One persistent guider connection owns the axis rates (the guider ties a rate to its connection); a lost connection is reopened on the next request.
- [ ] **Step 4:** Tests and clippy clean.
- [ ] **Step 5:** Commit: `alpaca: the telescope`

### Task 5: The app's switch and the image

**Files:** Modify `daemons/front/src/{route,backend,net}.rs` and tests, `daemons/front/stack-routes.json` or `route.rs`'s special cases, `os/build.sh`, `os/overlay/usr/lib/freestar/handover.sh`; create `os/overlay/etc/systemd/system/freestar-alpaca.service`, `tools/tests/test_alpaca_wiring.py`; update `daemons/README.md`, front and alpaca READMEs, `docs/STATUS.md`.

**Interfaces:** Consumes Task 3's control socket. Produces `Backend::Alpaca`; `alpaca_line(line, socket) -> Option<String>` beside `lp_line`, putting `alpaca_enable` into `get_setting` and `get_device_state` replies.

- [ ] **Step 1: Failing tests:** `set_setting_alpaca_enable_alone_goes_to_the_alpaca_daemon_under_handover` (and to stock without it); `replies_carry_our_alpaca_state`; `test_alpaca_wiring.py` (built, installed, unit conditioned on the hand-over flag, in `handover.sh` `DAEMONS` and `OWNERS`, not enabled at boot).
- [ ] **Step 2:** Run them: FAIL.
- [ ] **Step 3:** Implement. The unit follows `freestar-opticsd.service` (`Type=notify`). At start the daemon asks stock on loopback 4700 for `get_setting`; if stock says `alpaca_enable` true, it sends stock `false` (which stops stock's server) and turns ours on.
- [ ] **Step 4:** Front, alpaca and `uv run pytest` in `tools/` clean.
- [ ] **Step 5:** Commit: `front, os: the app's Alpaca switch is ours under the hand-over`

### Task 6: On the unit

**Files:** Create `docs/validation/alpaca-on-unit.md`; update `docs/unit-status.md`, `docs/STATUS.md`, deferred list.

- [ ] **Step 1:** Build, package (`out/p3i/zImage`), verify, install; confirm the slot.
- [ ] **Step 2:** The app's switch off and on: ports closed and open, state read back.
- [ ] **Step 3:** ConformU for the telescope, indoors, arm open. It slews: run only with targets the guider accepts and the scope clear to move. ConformU is a download; ask before installing it.
- [ ] **Step 4:** Stellarium 26.4: discover, slew, sync, stop (the owner drives it).
- [ ] **Step 5:** Under stars (a clear night): pulses in all four directions at 100, 500 and 2000 ms, each measured by plate solving a frame before and after; record smallest real step and backlash. This closes the telescope half of "done means measured".
- [ ] **Step 6:** Commit the notes.
