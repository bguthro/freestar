# App Session Recorder and Replayer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Record every decrypted message between the app and the imager through the front (debug only), and replay a recording's app side against a front, diffing replies and events by shape.

**Architecture:** A `Recorder` in `daemons/front` appends one JSON line per message to a private file while a flag file exists at front start. It is tapped at two places in `net.rs`: the decrypted client request, and every line the front seals for the client. `tools/validation/app_replay.py` reads a recording and drives a front with the `Rpc` class from `app_session.py`.

**Tech Stack:** Rust (front crate, serde_json), shell (`handover.sh`), Python 3 via uv (replayer, pytest).

**Spec:** `docs/superpowers/specs/2026-12-15-app-session-recorder-design.md`

## Global Constraints

- Recording only while `/home/pi/freestar/record-session` exists when the front starts. One file per front run in `/home/pi/freestar/recordings/`, mode 0600, directory 0700. Never to journald or the front's log.
- The front's own log still carries no request or reply bodies; the recorder is a separate file sink. A write failure disables the recorder and never breaks relaying.
- Handshake lines (`get_verify_str`, `verify_client`) are not recorded.
- Recorded line format: `{"t":<ms since the front started recording>,"c":<client number>,"d":"app"|"imager","m":<the JSON line parsed; the text as a string if it is not JSON>}`.
- Nothing recorded is committed. Test fixtures use made-up data only (no site coordinates).
- The replayer never sends `popen`, `format_emmc`, or anything to port 4350, and by default skips mount motion (`scope_park`, `scope_move_to_horizon`, `iscope_start_goto`, `scope_speed_move`) unless `--allow-motion`. It never runs against a stock boot's port 4700 directly; it targets the front (default 4705).
- Rust: `cargo test` and `cargo clippy --all-targets -- -D warnings` clean in `daemons/front`. Python: `uv run pytest` in `tools/`.
- Commits end with the two trailers (`Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`, `Claude-Session: https://claude.ai/code/session_01VrJF2bf1Rxr9UmxmVEEKmF`).

## Review Focus

1. Recording off (no flag): no file is created and relaying is unchanged. Task 1 and 2 tests.
2. The recording directory is unwritable or the disk is full: the front keeps relaying, the recorder turns itself off. Task 1 test.
3. Two clients at once: lines carry their own client number and never interleave inside a line. Task 2 test.
4. A line that is not JSON (or very long): recorded as a string, no panic. Task 1 test.
5. A recording with `popen` or `format_emmc`: the replayer refuses the whole file before sending anything. Task 4 test.

---

### Task 1: The recorder

**Files:**
- Create: `daemons/front/src/recorder.rs`; `daemons/front/src/recorder_tests.rs` (as `#[path]` test module, like `config_tests.rs`)
- Modify: `daemons/front/src/lib.rs` (add `pub mod recorder;`)

**Interfaces:**
- Produces:
  - `pub struct Recorder` (cheap to share in an `Arc`).
  - `Recorder::open_if_enabled(flag: &Path, dir: &Path) -> Option<Recorder>`: None when `flag` does not exist or the file cannot be created (one `warn_once`, no body).
  - `Recorder::record(&self, client: u64, from_app: bool, line: &str)`: appends one line in the format above, under one mutex, one `write_all` per record.
  - `Recorder::path(&self) -> &Path`.

- [ ] **Step 1: Write the failing tests** in `recorder_tests.rs`: `no_flag_means_no_recorder_and_no_file`; `a_record_is_one_json_line_with_client_direction_and_the_parsed_message` (assert `c`, `d` is `"app"`/`"imager"`, `m` equals the parsed input, `t` is a number); `a_line_that_is_not_json_is_recorded_as_a_string`; `the_file_is_0600_and_the_directory_0700` (unix mode bits); `an_unwritable_directory_gives_no_recorder`; `a_write_failure_turns_the_recorder_off_without_panicking` (use a file opened read-only through a test constructor `Recorder::from_file`, `#[cfg(test)]`); `records_from_many_threads_never_interleave_within_a_line` (8 threads x 50 records, every line parses).
- [ ] **Step 2: Run to verify they fail:** `cd daemons/front && cargo test recorder` fails to compile (no module).
- [ ] **Step 3: Implement** `recorder.rs`. File name `session-<unix seconds>.jsonl`. After a failed write set an `AtomicBool` off and skip later records.
- [ ] **Step 4: Run:** `cargo test recorder` passes; `cargo clippy --all-targets -- -D warnings` clean.
- [ ] **Step 5: Mutation check:** drop the 0600 mode; drop the off-switch on write failure; each must fail a test.
- [ ] **Step 6: Commit** `front: recorder (debug-only session recording sink)`.

### Task 2: Wire the recorder into the front

**Files:**
- Modify: `daemons/front/src/config.rs` (fields `record_flag: PathBuf` default `/home/pi/freestar/record-session`, `record_dir: PathBuf` default `/home/pi/freestar/recordings`, both read from front.json like `handover_flag`; add cases to `config_tests.rs`), `daemons/front/src/net.rs`
- Test: `daemons/front/tests/blackbox.rs`

**Interfaces:**
- Consumes: `Recorder` from Task 1; `Config.record_flag`, `Config.record_dir`.
- Produces: `Ctx.recorder: Option<Arc<Recorder>>`, opened once in `serve_with`; `Shared.client_no: u64` from a process-wide counter; `Shared::to_client(&self, line: &str) -> Option<Vec<String>>` = record (imager direction) then `self.step(|s| s.from_upstream(line))`. Replace the three existing `step(|s| s.from_upstream(..))` call sites (`deliver`, `Act::Deliver` in `run`, the upstream reader) with it. In the client loop, record each line of `up` (app direction) after `from_client` returns it and before dispatch. Handshake lines never reach `up`, and the `Version`/event lines from stock are recorded as imager lines.

- [ ] **Step 1: Write the failing black-box tests** (follow the existing fake-imager pattern in `blackbox.rs`): `with_the_flag_a_session_is_recorded_both_ways` (client sends `get_device_state` after the handshake; the file holds an `app` line with that method and an `imager` line with the reply, and no `verify_client` line); `without_the_flag_nothing_is_recorded_and_no_directory_is_made`; `two_clients_record_under_their_own_numbers`; `the_front_still_relays_when_the_recording_directory_is_unwritable`; `camera_events_delivered_by_the_hand_over_are_recorded_as_imager_lines`.
- [ ] **Step 2: Run:** `cargo test --test blackbox record` fails.
- [ ] **Step 3: Implement** the config fields and the wiring above.
- [ ] **Step 4: Run** the whole crate: `cargo test` and clippy; all existing tests still pass.
- [ ] **Step 5: Mutation check:** remove the app-direction tap; remove one of the three imager-direction sites (the camera event test must catch the `deliver` one); each must fail a test.
- [ ] **Step 6: Commit** `front: record the decrypted session when record-session exists`.

### Task 3: The switch

**Files:**
- Modify: `os/overlay/usr/lib/freestar/handover.sh` (new `record on|off|status` words; update the usage text and the header comment), `tools/tests/test_handover_wiring.py`

**Interfaces:**
- Produces: `handover.sh record on` creates the flag `${RECORD_FLAG:-/home/pi/freestar/record-session}` (0600 not needed, it is empty), then `systemctl restart freestar-front.service` only if that unit is active; `record off` removes it and restarts the same way; `record status` prints `on` or `off`. Refused (exit 1) unless `$ENABLED` exists (a Freestar boot). Restarting the front drops connected clients; the message says so.

- [ ] **Step 1: Write the failing wiring tests:** `record_on_creates_the_flag_and_off_removes_it` (run the script in a temp dir with `RECORD_FLAG`, `ENABLED`, and a stub `systemctl` first on PATH that logs its arguments); `record_is_refused_off_a_freestar_boot`; `record_restarts_the_front_only_while_it_runs`.
- [ ] **Step 2: Run:** `cd tools && uv run pytest tests/test_handover_wiring.py -k record` fails.
- [ ] **Step 3: Implement** in the script.
- [ ] **Step 4: Run** the whole file plus `shellcheck` if installed; all pass.
- [ ] **Step 5: Commit** `handover.sh: record on|off|status`.

### Task 4: The replayer

**Files:**
- Create: `tools/validation/app_replay.py`, `tools/tests/test_app_replay.py`
- Modify: `tools/validation/app_session.py` only if `Rpc` needs a small hook (prefer not).

**Interfaces:**
- Consumes: `Rpc(host, port, key_pem)` with `.call(method, params, timeout)`, `.next_event(timeout)`, `.events` from `app_session.py`.
- Produces:
  - `load(path) -> list[dict]`: parses the recording, raises `ValueError` naming the line number (never the body) on a bad line.
  - `refused(records) -> list[str]`: the forbidden methods present (`popen`, `format_emmc`).
  - `plan(records, allow_motion: bool) -> list[Step]`, where a `Step` has `method`, `params`, `gap_s`, `skipped_reason` (None, or `"motion"`), and `expected`: the recorded reply's `code`, the sorted result keys, and the ordered list of `(Event, state)` pairs seen until the next app request.
  - `shape(msgs) -> list` and `diff(expected, got) -> list[str]`: compare the code, the result key set, and the event `(name, state)` sequence with consecutive duplicates collapsed; values, ids and timestamps are ignored. Differences print as `method: expected ... got ...` lines naming no values.
  - CLI: `app_replay.py HOST --key PEM RECORDING [--port 4705] [--speed N] [--max-gap S] [--allow-motion]`; exit 1 on any diff or refusal; prints one summary line per step (method, code, ok/diff).

- [ ] **Step 1: Write the failing tests** with a hand-made recording fixture string (made-up values) and a `FakeRpc`: `load_names_the_bad_line_without_its_text`; `a_recording_with_popen_is_refused_before_anything_is_sent`; `the_same_replies_and_events_give_no_diff`; `a_missing_event_is_reported_by_name_and_state` (the 414 case: an `Exposure` `start` missing); `a_different_reply_code_is_reported`; `different_values_with_the_same_shape_give_no_diff`; `motion_methods_are_skipped_unless_allowed`; `gaps_are_capped_and_scaled_by_speed`.
- [ ] **Step 2: Run:** `cd tools && uv run pytest tests/test_app_replay.py` fails.
- [ ] **Step 3: Implement** the functions and the CLI. Events are collected until the next step's send time; a step waits for its reply, then drains events for the recorded gap (capped).
- [ ] **Step 4: Run** the new file and the whole `tools` suite; all pass.
- [ ] **Step 5: Mutation check:** compare values as well as shape (must fail `different_values...`); drop the refusal (must fail); each must fail a test.
- [ ] **Step 6: Commit** `tools: app_replay.py (replay a recorded app session against the front, diff by shape)`.

### Task 5: Docs, release, first recording

**Files:**
- Modify: `CLAUDE.md` (a line under the conventions: the recorder is the one place bodies are written, debug-only, private, never committed), `docs/STATUS.md` (also bring it up to release 414: it still names 407), `docs/research/deferred.md` (pure-stock boot recording, approach A; the normalization rules to settle after the first pair of recordings), `docs/validation/app-run.md` (a "Recording a run" section: `handover.sh record on`, the run, `record off`, copy the file to a private folder, delete it on the unit).

- [ ] **Step 1:** write the docs above; `uv run pytest` in `tools/` still passes (wiring tests read some docs).
- [ ] **Step 2: Commit** `docs: the session recorder`.
- [ ] **Step 3: Build the release** from a clean tree in the background (`os/build.sh out/p2 out/os`), package with `out/p3i/zImage`, verify. **Ask the owner before installing.**
- [ ] **Step 4: Owner-run recordings** (the owner is at the app; I never run it): hand-over off, `record on`, the owner runs a 5-frame continuous capture; then hand-over on, the same run. Copy both files to the scratchpad; settle the shape rules from the pair; replay the off recording against the on front with `app_replay.py` and read the diff. Record the result in `docs/validation/app-run.md`. Delete the scratchpad copies and the unit's recordings afterwards.
