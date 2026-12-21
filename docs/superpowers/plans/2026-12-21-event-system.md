# The event system Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Project rule (CLAUDE.md): no subagents unless the owner asks, so the default here is `superpowers:executing-plans`.

**Goal:** Every event a Freestar daemon sends is built by one named function in one crate, checked on the host against the spec's schema, and every spec event has a registry row saying where it stands.

**Architecture:** A path-dependency crate `daemons/events` (`freestar-events`, like `freestar-telemetry`) holds one constructor per event shape (returning `serde_json::Value` without `Timestamp`), a `registry.json`, a vendored copy of the spec's event catalog and schemas, and a `event-samples` binary. Three Python tests in `tools/tests/` check conformance, registry completeness and the absence of event literals outside the crate. Each daemon then moves its emitters to the crate, one daemon per commit, with a release install and a unit check after each.

**Tech Stack:** Rust (serde_json), Python (pytest, jsonschema, pyyaml, as the existing conformance tests), the vendored seestar-spec (CC0).

**Spec:** `docs/superpowers/specs/2026-12-21-event-system-design.md` (approved 2026-12-21). Read it first; this plan only adds the decisions the spec leaves to the builder.

## Global Constraints

- Move existing emitters only. Do **not** build the `to-build` events; they become deferred rows.
- Behavior on the wire does not change: same event names, same members, same order of emission. Key order inside one event is not part of the contract (`camera` sends them alphabetically).
- The vendored spec is copied from `~/Development/seestar-spec` (commit `cb1c987`), never edited; its commit and date go in `daemons/events/spec/REVISION`.
- Samples and tests use made-up values only. The owner's site (latitude, longitude, altitude/azimuth with times) never appears.
- No new third-party Rust dependency (`serde_json = "1"` only). The crate does not log, and event bodies are never logged.
- Cross-builds for `armv7-unknown-linux-gnueabihf` like the other daemons: `os/build.sh` mounts all of `daemons/`, so `freestar-events = { path = "../events" }` needs no build-script change.
- Per crate before each commit: `cargo test` (camera and imaging: `-- --test-threads=1`) and `cargo clippy --all-targets -- -D warnings`. Python: `uv run pytest` in `tools/`.
- Every commit ends with the two trailers from CLAUDE.md. Commit and push straight to `main`. No edits to tracked files while `os/build.sh` runs.
- Each daemon commit updates that daemon's `README.md` and its row in `daemons/README.md` if either describes events. American spelling.
- Stock stays untouched: events stock sends (relayed by the front) are not built here.

## Review Focus

1. A guider event whose numbers print differently after the move (`1` against `1.0`, `-0.0`, `1e-5`): the guider builds text by hand and the schema says `number`, so JSON parses either, but the app and `seestar_alp` compare text. Pin each guider event's exact line.
2. An event emitted under two different state sets by two daemons (`View`, `Stack`, `Exposure`, `AutoFocus`, `ContinuousExposure` are each built in more than one daemon): the move must not merge shapes that differ in members (for example `Stack fail` has two shapes).
3. `route` members: some events carry `"route": ["View"]`, some `[]`, some none. A constructor that fixes the wrong route changes where the app files the event.
4. The `Timestamp`: constructors omit it and each sender adds it; a sender that added none before (a relayed line) must still add none.
5. A call site inside a `#[cfg(test)]` block or a test file that builds an event literal to assert on: those stay literals (they are expectations), and the literal-ban test must skip test code.

---

## File Structure

- Create `daemons/events/Cargo.toml`, `src/lib.rs`, `src/view.rs`, `src/stack.rs`, `src/goto.rs`, `src/guiding.rs`, `src/updater.rs`, `src/system.rs`, `src/bin/event-samples.rs`, `registry.json`, `exceptions.json`, `README.md`, `spec/` (vendored).
- Create `tools/tests/test_events_crate.py`: one file holds all the Python tests.
- Modify each daemon's emitters (listed per task), its `Cargo.toml`, `README.md`, and `daemons/README.md`.
- Modify `tools/validation/spec_shapes.py` (a `root` parameter, Task 1), `docs/research/deferred.md`, `docs/STATUS.md`, `docs/unit-status.md`, `tools/README.md`.

## Conventions every constructor follows

- Signature: `pub fn <event>_<case>(<required members>) -> serde_json::Value`, in the module for its area. Example shape: `pub fn working(lapse_ms: u64, mode: &str, cam_id: u64, lp_filter: bool, gain: u64) -> Value` in `view.rs` for `View working`. The module path plus name is what `event-samples` prints (`"view::working"`).
- The returned object holds `Event`, the state members and `route` as the call sites do today; never `Timestamp`.
- One constructor per distinct shape found in the daemon's call sites. Two sites with the same members share one. Members the spec marks optional become parameters only when some site sets them.
- Every `pub fn` has an entry in `samples()` in `src/lib.rs`: `Vec<(&'static str, Value)>`, built from made-up arguments.

---

### Task 1: The crate, the vendored spec, the registry and the three tests

**Files:**
- Create: `daemons/events/` as listed above (modules empty except `lib.rs`), `tools/tests/test_events_crate.py`
- Modify: `tools/validation/spec_shapes.py` (let `doc()` and the schema loader take the spec root, defaulting to `SPEC`)

**Interfaces:**
- Produces: `freestar_events::samples() -> Vec<(&'static str, serde_json::Value)>`; the binary `event-samples` printing one line per sample, `{"fn": "view::working", "event": {...}}`; `registry.json` with keys `"<area>/<Event>"` (areas `control`, `guider`, `updater`) and values `{"status": "ours|stock|not-applicable|to-build", "owner": "<daemon>" (ours only), "reason": "..." (every row except ours may omit; ours optional gap note)}`; `PENDING` in the Python test: the list of daemons not yet moved.

- [ ] **Step 1: Vendor the spec.** Copy from `~/Development/seestar-spec` into `daemons/events/spec/`: `catalog/control/{events,schemas}`, `catalog/guider/{events,schemas}`, `catalog/updater/events` plus any schemas it refers to, `catalog/common`, `LICENSE`, and write `REVISION` in the style of `daemons/guider/spec/REVISION` (commit `cb1c987`, today's date, what was and was not copied). Expected: `find daemons/events/spec -name '*.yaml' | wc -l` is non-zero and `ls daemons/events/spec/catalog/*/events | grep -c yaml` totals 111.

- [ ] **Step 2: Write the failing completeness test** `test_registry_matches_vendored_catalog` in `tools/tests/test_events_crate.py`: the set of `registry.json` keys equals the set of `<area>/<name>` from `spec/catalog/*/events/*.yaml`, every row's status is one of the four, every row that is not `ours` has a non-empty `reason`, every `ours` row has an `owner` that is a directory under `daemons/`. Run `cd tools && uv run pytest tests/test_events_crate.py -k registry -v`. Expected: FAIL (no `registry.json`).

- [ ] **Step 3: Write `registry.json`** (classification below). Run the same test. Expected: PASS.

  **First classification (the owner reviews this table; reasons go in the file).** Counts: control 75, guider 33, updater 3.
  - `ours`, control (21): `AutoFocus`(camera, imaging, front), `AutoGoto`, `AutoGotoStep`, `PlateSolve`, `Initialise`, `ScopeGoto`, `Target`, `ViewPlan` (front), `AviRecord`, `ContinuousExposure`, `DiskSpace`, `FocuserMove`, `RTSP`, `SaveImage`, `Setting`, `View` (camera), `DarkLibrary`, `Exposure`, `Stack` (imaging), `Version` (updater), `PiStatus` (system). `owner` is the daemon that builds the most shapes; the file lists one.
  - `ours`, guider (26): `Calibrating`, `CalibrationComplete`, `CalibrationDataFlipped`, `CalibrationFailed`, `GuideStarLostTooMuch`, `GuideStep`, `GuidingDithered`, `GuidingStopped`, `LockPositionLost`, `LockPositionSet`, `LoopingExposures`, `LoopingExposuresStopped`, `MountMode`, `MoveByAngle`, `Paused`, `Resumed`, `ScopeHome`, `ScopeMoveToHorizon`, `ScopeTrack` (gap note: no event at a view start), `SettleBegin`, `SettleDone`, `Settling`, `StarLost`, `StarSelected`, `StartCalibration`, `StartGuiding`. `ours`, updater (2): `Receive`, `Update`.
  - `stock` (stock still runs the function and the front relays its event): `WheelMove`, `WheelSlotNum`, `Station`, `CompassCalibration`, `EqModePA`, `3PPA`, `CalibGSensor`, `BalanceSensor`, `GSensorMove`, `BattHiTempShutdown`, `DeviceChange`, `DiskEject`, `MountUpdate`, `Client`, `ScopeMoveRound`, `Dither`, `Settle`, `RestartGuide`.
  - `not-applicable`: legacy autosave (`FirstDelay`, `FrameDelay`, `LoopingFrames`, `MeridianFlip`, `MountSettle`, `Sequence`, `TargetChange`, `TargetDelay`), 64-bit or firmware 9.75 only (`MotionDetection`, `MotionMonitor`, `SkyReplay`, `SmartFollow`, `updater/OtaUpdate`), `FactoryTestControl`, `Demonstrate`, `AIProcess`, `INDIServer`, `AviRtmp`.
  - `to-build` (a function or behavior we lack; each gets a deferred row): `AutoExp`, `BatchStack`, `PlanetStack`, `FindStar`, `CreateHPC`, `CreateCalibFrame`, `Annotate`, `ScanSun`, `ObjectTrack`, `CheckPhotoMetry`, `ExportImage`, `GoPixel`, `Sleep`, `SecondView`, `SelectCamera`, `Alert`, `AppStateChange`, `CameraStateChange`, `AutoOpenDevice`, `ViewTargetNameChanged`, and guider `AppState`, `AutoCloseMount`, `AutoOpenCamera`, `MountConnection`, `StarPos`, `Temperature`.
  - Any event not placed above: read its spec card and the stock baseline (`docs/validation/stock-baseline-2026-12-21.md`), and put it in the nearest class with a reason; never leave a row blank.

- [ ] **Step 4: Write the failing conformance test** `test_every_sample_validates_against_its_schema`: run `cargo run --quiet --manifest-path daemons/events/Cargo.toml --bin event-samples`, parse each line, add `"Timestamp"` as a string in the format the front's `event_line` produces (read `daemons/front/src/backend.rs`), resolve `<area>/<Event>` for the sample's `Event` (a sample belongs to the area of its registry row; an event in two areas must name which in its sample key, e.g. `"fn": "guiding::scope_goto"` maps by module) and validate with the schema via `spec_shapes.violations` (use the vendored root). Also `test_samples_name_only_ours_rows`: every sample's event has a registry row with status `ours`. Run. Expected: FAIL (no crate).

- [ ] **Step 5: Create the crate** (`Cargo.toml` like telemetry's: `freestar-events`, lib `freestar_events`, `serde_json = "1"`, bin `event-samples`; copy `rust-toolchain.toml` from telemetry), `lib.rs` with `pub mod view; pub mod stack; pub mod goto; pub mod guiding; pub mod updater; pub mod system;` and `pub fn samples()` returning an empty vec, the binary, and a Rust unit test that every `pub fn` named in `src/*.rs` (textual `pub fn name(`) appears in `samples()` (`every_constructor_has_a_sample`). Run `cd daemons/events && cargo test && cargo clippy --all-targets -- -D warnings`, then the two Python tests. Expected: all PASS (zero samples validate trivially).

- [ ] **Step 6: Write the failing no-literals test** `test_no_event_literal_outside_the_crate`: scan `daemons/*/src/**/*.rs` except `daemons/events/` and `daemons/*/spec/`, cutting each file at its first `#[cfg(test)]` and skipping `*_tests.rs` and `tests/`; fail on a match of `"Event"\s*:` or `\\"Event\\"` (escaped, for string-built lines) or a call `protocol::event(`/`.emit(` with a string-literal name. Files of daemons listed in `PENDING` (all six at this point: `camera imaging front guider system updater`) are allowed. Run. Expected: PASS now (everything is pending) and the test's docstring says each daemon task removes its name from `PENDING`. Add `test_pending_daemons_are_the_only_ones_with_literals`: a daemon *not* in `PENDING` has zero hits and a daemon *in* `PENDING` still has at least one (so a finished move cannot be forgotten). Expected: PASS.

- [ ] **Step 7: Add the completeness rule for constructors.** `test_ours_rows_have_constructors`: for each `ours` row whose owner is not in `PENDING`, some sample has that `Event`; `exceptions.json` (`{"<area>/<Event>": "reason"}`, empty to start) lists the rare row exempted. Expected: PASS (all pending).

- [ ] **Step 8: README and commit.** `daemons/events/README.md` (what it is, the conventions above, how to add a constructor, how to take in a newer spec), a row in `daemons/README.md` (library, built, host-tested), a line in `tools/README.md`. Run `uv run pytest` in `tools/` and the crate's tests. Commit: `events: the crate, the vendored spec, the registry and the three tests`.

---

### Task 2: Move `camera` (viewd, camerad)

**Files:**
- Modify: `daemons/camera/Cargo.toml` (`freestar-events = { path = "../events" }`), `src/view/control.rs`, `src/view/state.rs`, `src/view/manual.rs`; any camerad/stream emitters found by `grep -rn '"Event"' daemons/camera/src`
- Create: constructors in `daemons/events/src/view.rs` (and `stack.rs` for `AutoFocus`, `FocuserMove`, `SaveImage`, `DiskSpace` if the module split below says so)
- Modify: `registry.json` owners if a row's owner changes, `tools/tests/test_events_crate.py` (`PENDING`)

**Interfaces:**
- Consumes: Task 1's crate, `samples()`, tests, `PENDING`.
- Produces: constructors for the 13 camera shapes: `View` working/cancel/fail, `ContinuousExposure` working/cancel/fail, `DiskSpace`, `FocuserMove`, `SaveImage` (two sites), `Setting` (three shapes: `wide_cam`+`stack`, `wide_cam`+`ae_bri_percent`, `wide_cam`+`rtsp_roi_index`), plus `RTSP` and `AviRecord` (read their sites). Module rule: `view.rs` for `View`, `ContinuousExposure`, `Setting`, `RTSP`, `AviRecord`, `SaveImage`, `DiskSpace`, `FocuserMove`; `AutoFocus` goes in `stack.rs` because imaging also builds it (Task 3 reuses the constructors written here).

- [ ] **Step 1: Write the failing conformance coverage.** For each camera shape add a `samples()` entry (made-up arguments) calling the constructor you are about to write, and the Python `test_ours_rows_have_constructors` for `camera`-owned rows; remove `camera` from `PENDING` in the test. Run the Python tests. Expected: FAIL (constructors missing, literals still present).
- [ ] **Step 2: Write the constructors** in `view.rs`/`stack.rs`, one per shape in the table of the Task 2 interface; read each call site first and copy members exactly. Run `cd daemons/events && cargo test` and the Python conformance test. Expected: samples validate against the schemas. Where a sample fails the schema, the schema is right unless the call site shows stock sends it the same way: if a shape is ours-not-in-spec (`lapse_ms`, `count`, `frames`, `dropped_reason`), add it to `exceptions.json` under a `"fields"` note rather than editing the spec copy, and extend the conformance test to ignore only those named extra members.
- [ ] **Step 3: Move the call sites** in the three view files to the constructors; each site keeps adding `Timestamp` the way it does now. Run `cd daemons/camera && cargo test -- --test-threads=1 && cargo clippy --all-targets -- -D warnings`. Expected: all pass with no test edits (the existing tests assert names, members and order, and are the regression check). A test that must change means the move changed an event: fix the move.
- [ ] **Step 4: Literal-ban and docs.** Run the Python suite; `camera` has no non-test literals left. Update `daemons/camera/README.md` (events now come from `freestar-events`) and the `daemons/README.md` row. Commit: `events: viewd builds its events through the crate`.
- [ ] **Step 5: Install and check** (owner's standing permission, one release at a time). Build and package as in CLAUDE.md, park, upload, wait for `pending: no`. On the unit: `uv run --quiet --with cryptography tools/validation/spec_shapes.py control 192.168.11.124 --key /Users/bguthro/dev/seestar_private_key.pem` (host on the command line only), expecting "0 with problems"; then one star view start and stop through the front, expecting the stop sequence `ContinuousExposure cancel, View cancel star, Setting, View cancel none`. Record in `docs/unit-status.md` (release row) and a line in the validation note `docs/validation/event-system-on-unit.md` (create it in this task; later tasks add a section each). Commit the docs.

---

### Task 3: Move `imaging` (stackd)

**Files:**
- Modify: `daemons/imaging/Cargo.toml`, `src/stackd.rs`, `src/stocktemp.rs`, `src/bin/stackd.rs`
- Create: constructors in `daemons/events/src/stack.rs`
- Modify: `tools/tests/test_events_crate.py` (`PENDING`), `daemons/imaging/README.md`, `daemons/README.md`

**Interfaces:**
- Consumes: `stack::auto_focus_*` from Task 2 if the shapes match; Task 1 tests.
- Produces: constructors for `Stack` (`start`, `working` x3 by member set, `frame_complete`, `complete` x2 by member set, `fail` x2, `cancel`), `Exposure` (`start` x2 shapes, `working` x2, `downloading`, `complete` x2, `fail`, `cancel`), `DarkLibrary`, `AutoFocus` working. Two shapes of `Stack fail` and `Stack complete` exist (members `error,code,cont_capt_frame,route` against `error,code,lapse_ms,stacked_frame,dropped_frame,can_annotate`): they stay two constructors.

- [ ] **Step 1: Write the failing samples and remove `imaging` from `PENDING`** (as Task 2 Step 1). Expected: FAIL.
- [ ] **Step 2: Write the constructors**, reading each of the ~20 call sites. The `dropped_reason` member of one `Stack` shape is ours and not in the spec; record it as in Task 2 Step 2. Run the crate and conformance tests. Expected: PASS.
- [ ] **Step 3: Move the call sites.** Where a site builds the event from a `state` variable (`state=state` in the inventory), the constructor takes `state: &str`, not one function per state. Run `cd daemons/imaging && cargo test -- --test-threads=1 && cargo clippy --all-targets -- -D warnings`. Expected: all pass, including the 53 stackd tests, with no test edits.
- [ ] **Step 4: Docs and commit** (`events: stackd builds its events through the crate`).
- [ ] **Step 5: Install and check** as Task 2 Step 5, plus a dark start, stop and restart through the front on the unit (`start_create_dark`, `stop_create_dark`, a second start) expecting the same answers as release 734 (0, 0, 0) and `spec_shapes.py control` clean. Wheel back to 1, focuser unchanged (1563). Append to the validation note and unit-status.

---

### Task 4: Move `front`

**Files:**
- Modify: `daemons/front/Cargo.toml`, `src/goto.rs`, `src/events.rs`, `src/initialize.rs`, `src/plan.rs`, `src/session.rs`, `src/backend.rs`
- Create: constructors in `daemons/events/src/goto.rs` (`AutoGoto`, `AutoGotoStep`, `PlateSolve`, `ScopeGoto`, `Target`, `ViewPlan`, `Initialise`, and the goto-owned `AutoFocus fail`); reuse `view::`/`stack::` constructors for the `View`, `ContinuousExposure`, `DarkLibrary`, `Stack` events the front rebuilds
- Modify: `PENDING`, `daemons/front/README.md`, `daemons/README.md`

**Interfaces:**
- Consumes: constructors from Tasks 2 and 3 (the front builds `View working/cancel`, `ContinuousExposure working/cancel`, `DarkLibrary working`, `Stack fail` too; use the same functions when the members match, else add a constructor).
- Produces: `goto::*` constructors for the 21 front shapes. The `AutoGoto`/`PlateSolve`/`Target`/`ViewPlan` sites that take a `state` variable take `state: &str`.

Relayed lines (stock's and the daemons' events that `events.rs` hands on without rebuilding) are **not** built here; `events.rs` keeps relaying them. The `Exposure` and `Stack` literals in `front/tests/blackbox.rs` are test expectations and stay.

- [ ] **Step 1: Failing samples, `front` out of `PENDING`.** Expected: FAIL.
- [ ] **Step 2: Constructors.** Run crate and conformance tests. Expected: PASS.
- [ ] **Step 3: Move the call sites.** `cd daemons/front && cargo test && cargo clippy --all-targets -- -D warnings`. Expected: all pass (218 lib + 66 + 10) with no test edits.
- [ ] **Step 4: Docs and commit** (`events: the front builds its events through the crate`).
- [ ] **Step 5: Install and check.** `spec_shapes.py control` clean; through the front: `scope_goto`-free checks only (no slews): a view start and stop, a dark during a view answering 524, `iscope_start_stack` answering as before. Goto and plan events are covered by host tests; they are not slewed for this check (a slew needs the owner's permission and a clear sky); note this in the validation note as not seen on the unit.

---

### Task 5: Move `guider`

**Files:**
- Modify: `daemons/guider/Cargo.toml`, `src/guiding.rs` (`emit`), `src/protocol.rs` (`event`), and every other site found by `grep -rn 'emit(\|protocol::event(' daemons/guider/src`
- Create: `daemons/events/src/guiding.rs`
- Modify: `PENDING`, `daemons/guider/README.md`, `daemons/README.md`

**Interfaces:**
- Consumes: Task 1.
- Produces: one constructor per guider event shape (26 events; the inventory shows 9 shapes via `.emit(` and the rest through other paths: find them all), plus `guider::protocol::event_value(v: &Value) -> String`, the line serializer: `{"Event":..,"Timestamp":..,<members in the Value's order>}\r\n`, replacing the `(name, members)` builder. The guider's `serde_json` has `preserve_order`, so member order is the constructor's order and matches today's text.

- [ ] **Step 1: Write the failing pins first** (Review Focus 1): in `daemons/guider/src/protocol_tests.rs` or `guiding_tests.rs`, one test `guider_event_lines_are_unchanged` that, for every guider event shape, builds the line the **current** code builds (copy today's exact output from running the existing code, with the timestamp replaced by a fixed string) and asserts the new path yields the identical text. Write this against the current `protocol::event` first and run it: Expected: PASS before the move (it pins today). Then the samples and `PENDING` change: Expected: FAIL.
- [ ] **Step 2: Constructors in `guiding.rs`** (the events crate's module), each returning a `Value` with members in today's order and numbers as `f64`/`i64` as today's `num()` prints them; if `num()` prints a number a `Value` cannot reproduce byte-for-byte, keep a one-line helper in the crate that does and pin it with the Step 1 test.
- [ ] **Step 3: Move the call sites; replace `emit(name, &[(k,v)])` with `emit(value)`.** `cd daemons/guider && cargo test && cargo clippy --all-targets -- -D warnings`. Expected: all pass, the Step 1 pins unchanged.
- [ ] **Step 4: Docs and commit** (`events: the guider builds its events through the crate`).
- [ ] **Step 5: Install and check.** `spec_shapes.py guider 192.168.11.124` expecting the two known stock-behavior problems only (`get_pixel_scale` null, `scope_get_beep_volume` 207) and no new one; `handover.sh status`; the guider events themselves are covered by the Step 1 pins (the mount is parked indoors; no guiding runs).

---

### Task 6: Move `system` and `updater`

**Files:**
- Modify: `daemons/system/Cargo.toml`, `src/protocol.rs`; `daemons/updater/Cargo.toml`, `src/protocol.rs`
- Create: `daemons/events/src/system.rs` (`PiStatus`, found by reading how `system/src/protocol.rs` builds it; the earlier grep saw it only as an escaped string) and `daemons/events/src/updater.rs` (`Version`, `Receive`, `Update`)
- Modify: `PENDING` (both), the two READMEs, `daemons/README.md`

**Interfaces:**
- Consumes: Task 1. Produces: `system::pi_status(...)`, `updater::version(...)`, `updater::receive(...)`, `updater::update(...)` (arguments from the call sites). `Version` is under the `control` area in the registry; the others under `updater`.

- [ ] **Step 1: Failing samples and pins**: as Task 5 Step 1 (existing protocol tests pin names and members; add one line-text pin for each of the four events if the tests do not already assert the full line). Expected: FAIL.
- [ ] **Step 2: Constructors.** Expected: conformance PASS. `PiStatus` is a sparse delta: its sample is one valid delta; the schema decides which members are optional.
- [ ] **Step 3: Move the sites.** `cargo test && cargo clippy --all-targets -- -D warnings` in both crates. Expected: pass, no test edits.
- [ ] **Step 4: Docs and commit** (`events: system and updater build their events through the crate`).
- [ ] **Step 5: Install and check.** `spec_shapes.py control` clean (it ignores `PiStatus` noise by design, so also run one `get_device_state` read and look for a `PiStatus` event in the front session); then `freestar status` shows `pending: no`.

---

### Task 7: Close out

**Files:**
- Modify: `tools/tests/test_events_crate.py` (`PENDING = []`, then delete the `PENDING` mechanism and the allowlist branch), `docs/research/deferred.md`, `docs/STATUS.md`, `docs/unit-status.md`, `docs/validation/event-system-on-unit.md`, `tools/README.md`, `tools/validation/spec_shapes.py` (`events` mode: note that the conformance test supersedes it for our own events, and keep it)

- [ ] **Step 1: Remove the pending mechanism.** `PENDING = []` first; run `uv run pytest` in `tools/`. Expected: PASS (every daemon already moved). Then replace the two pending tests with the plain rule: zero literals outside the crate and every `ours` row has a constructor. Run. Expected: PASS.
- [ ] **Step 2: Prove the guards bite.** In scratch (not committed): add `json!({"Event":"Foo"})` to a daemon file, run the no-literal test, expect FAIL; add a registry row removal, expect the completeness test to FAIL; revert both. Record the three outcomes in the validation note.
- [ ] **Step 3: Deferred rows.** One row per `to-build` group in `docs/research/deferred.md` (date 2026-12-21, reason, where picked up, a leading tag: `AutoExp`, `BatchStack`, `PlanetStack`, `FindStar`, `CreateHPC`, `CreateCalibFrame`, `Annotate`, `ScanSun`, `ObjectTrack`, `CheckPhotoMetry` are `[host, day]` per function; the plumbing group `Alert`, `AppStateChange`, `CameraStateChange`, `AutoOpenDevice`, `SelectCamera`, `SecondView`, `ViewTargetNameChanged` is `[host]`; the guider group `AppState`, `AutoCloseMount`, `AutoOpenCamera`, `MountConnection`, `StarPos`, `Temperature` is `[host]`; `ScopeTrack` start events keep their existing `[owner]` row, now naming the registry's gap note).
- [ ] **Step 4: Docs.** `docs/STATUS.md` (a row for the event system; external, no release numbers), `docs/unit-status.md` (release rows from Tasks 2 to 6 already added; add the final state and the open check "events seen in the app"), the validation note summary (what ran per release, what was host-only, the goto events not seen on the unit). Run `uv run pytest` in `tools/` and each crate's tests one last time; read the output. Commit: `events: the pending list is empty; deferred rows for the events we do not build`.

---

## Self-review

- **Spec coverage:** crate and constructors (Tasks 1 to 6); registry and its classification (Task 1); vendored spec (Task 1); the three tests (Task 1, tightened in Task 7); migration order camera, imaging, front, guider, system and updater with a unit check after each (Tasks 2 to 6); `to-build` rows deferred (Task 7); docs per daemon (each task) and `spec_shapes.py events` kept (Task 7). The spec's "per-shape constructors, no free-form builder" is the Conventions section.
- **Type consistency:** `samples()`, `event-samples`, `registry.json` keys `<area>/<Event>`, `exceptions.json`, `PENDING`, `freestar_events` are used the same way in every task.
- **Spec gaps this plan settles (builder calls):** `PENDING` list as the single migration switch for both the no-literal and the has-constructor tests; extra members that are ours and not in the spec (`lapse_ms` on some shapes, `count`, `frames`, `dropped_reason`) are recorded in `exceptions.json` and ignored by name in the conformance test, so the spec copy stays unedited; the guider keeps its own line serializer and takes a `Value`.
- **Not checked by this plan:** whether stock actually sends each event placed in `stock` (the table is a proposal and a wrong row costs nothing at runtime); slews for the goto events; the armv7 cross-build of the crate until Task 2 Step 5 builds it.
