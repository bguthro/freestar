# 4z switch-over: camera hand-over Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. (The owner has said: do not spawn subagents unless asked; use executing-plans.)

**Goal:** With one switch on, the Seestar app's camera-dependent requests are answered by Freestar's daemons (stackd, viewd) through the front, while stock's imager keeps running camera-less and answers everything else; the switch off restores today's behaviour exactly.

**Architecture:** The front (`daemons/front`) gets a third request target, `Stack`, next to `Stock` and `System`: a route file names the methods and which daemon answers them; a small one-request-per-connection Unix client calls the daemon outside the dispatch lock; one process-wide event pump polls both daemons' `poll_events` and broadcasts the events to every verified client. The 4800 image port is redirected to viewd by an iptables hook like the front's 4700 one. A `freestar-handover on|off` script and a flag file switch it; with the flag, `stock-world.sh` leaves the camera nodes out of the stock world's `/dev` and the `Conflicts=` between camerad and stock-world is cleared by a runtime drop-in.

**Tech Stack:** Rust (front, imaging, camera crates), POSIX sh, systemd units, Python (uv) wiring tests.

**Spec:** `docs/superpowers/specs/2026-12-14-switch-over-design.md`. Evidence for the hinge: `docs/validation/camera-less-stock-on-unit.md`.

## Global Constraints

- Every commit ends with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` and `Claude-Session: <the session URL>`; commit and push straight to `main`.
- Rust: `cargo test` and `cargo clippy --all-targets -- -D warnings` clean per crate; Python: `uv run pytest` in `tools/`. Tests first: watch each fail.
- Never log request or reply bodies; log method names, counts and outcomes only.
- The switch is off by default and a release never turns it on. Off means byte-for-byte the routing of release 0.3.1-372.
- No camera module load or unload at runtime. Freestar daemons run only under a Freestar boot. Never upload on port 4350 on a stock boot.
- The observing site never appears in the repo, fixtures, logs or events.
- The Seestar app is never run by the agent; the app run is the owner's, with the owner present, after the updater refusal is checked.
- Any mount or wheel motion on the unit needs the unit owner's permission for that motion; the plan names the one test that does it (Task 9).
- Every deferral goes in `docs/research/deferred.md`; keep `docs/STATUS.md` current; no apostrophes in `os/build.sh` comments.

## Review Focus

- The stack or view daemon is down, slow or restarts mid-session: the client gets stock's error reply for that request, never a hang, and later requests still work.
- Request ids that are strings, huge numbers, null or missing: the reply carries the client's id back unchanged.
- Two clients connected, one reconnecting: each event is delivered once to each connected client; a new client gets none of the old ones.
- A batch with a camera method and a stock method: both answered, in order.
- Switch off (or flag removed mid-session): camera methods go to stock as before and the event pump stops polling.
- A slow stack reply (a 5 s read timeout) must not block other requests from the same client or the stock reader.

---

## File Structure

- Create `daemons/front/stack-routes.json` (installed to `/usr/share/freestar/stack-routes.json`): method to backend table.
- Create `daemons/front/src/backend.rs`: the one-request Unix client and the reply translation.
- Create `daemons/front/src/events.rs`: the event pump and the client registry.
- Modify `daemons/front/src/{config.rs,route.rs,dispatch.rs,net.rs,session.rs,lib.rs,main.rs}`.
- Create `os/overlay/usr/lib/freestar/freestar-handover` (script), `os/overlay/usr/lib/freestar/view-redirect.sh`, `os/overlay/etc/systemd/system/freestar-viewd.service`, `os/overlay/etc/systemd/system/freestar-handover.service`; modify `os/overlay/usr/lib/freestar/stock-world.sh`, `os/build.sh`.
- Create `tools/tests/test_handover_wiring.py`, `tools/validation/app_session.py`, `docs/validation/app-run.md`; create `tools/research/method_owners.py` and its generated `docs/research/method-owners.md`.

---

### Task 1: The route file and the method owners table

**Files:**
- Create: `daemons/front/stack-routes.json`, `tools/research/method_owners.py`, `docs/research/method-owners.md` (generated)
- Test: `daemons/front/src/route_tests.rs`, `tools/tests/test_method_owners.py`

**Interfaces:**
- Produces: the JSON `{"version": 1, "routes": {"<stock method>": "stack" | "view"}}`. Initial `stack`: `iscope_start_stack`, `iscope_stop_stack`, `start_create_dark`, `stop_create_dark`, `stop_exposure`, `start_single_expose`, `start_exposure`, `start_auto_focuse`, `stop_auto_focuse`, `get_dark_files`, `get_stack_info`, `get_stack_state`, `save_stack`, `clear_stack`. Initial `view`: `iscope_start_view`, `iscope_stop_view`. (These are exactly what `StackService::call` and `ViewService::call` answer, minus `poll_events`, which only the pump uses, and `get_view_state`, which Task 5 merges.)
- `method_owners.py --catalog DIR` writes `docs/research/method-owners.md`: every catalog method with its owner (`stack`, `view`, `system` from `daemons/system/classification.json`, `merge`, `refuse`, or `stock`), counts per owner, and the list of methods owned by nobody but stock.

- [ ] **Step 1: Write the failing tests.** In `route_tests.rs`: `stack_routes_file_has_the_methods_the_daemons_answer` reads `daemons/front/stack-routes.json` and asserts the two sets above exactly. In `tools/tests/test_method_owners.py`: `test_no_method_is_in_two_owner_lists` (stack/view/system/refuse sets are disjoint, read from the three files) and `test_the_generated_table_matches_the_script` (skipped when the spec catalog directory is absent).
- [ ] **Step 2: Run them.** Expected: FAIL (no file).
- [ ] **Step 3: Write `stack-routes.json` and `method_owners.py`** (read the catalog the way `tools/research/command_usage.py` does).
- [ ] **Step 4: Run them.** Expected: PASS. Generate `docs/research/method-owners.md` once.
- [ ] **Step 5: Commit.**

### Task 2: A `Stack` route target, behind the flag

**Files:**
- Modify: `daemons/front/src/config.rs`, `daemons/front/src/route.rs`; Test: `daemons/front/src/route_tests.rs`, `config_tests.rs`

**Interfaces:**
- `Config` gains `stack_routes: PathBuf` (default `/usr/share/freestar/stack-routes.json`), `stack: PathBuf` (`/run/freestar/stack.sock`), `view: PathBuf` (`/run/freestar/view.sock`), `handover_flag: PathBuf` (`/home/pi/freestar/camera-handover`); `front.json` keys `stack_routes`, `stack`, `view`, `handover_flag` override them.
- `route.rs`: `pub enum Backend { Stack, View }`; `Target` gains `Stack(Backend)`; `Routes::load` also reads the route file; `Routes::target(&self, text: &str, handover: bool) -> Target`.
- Rule: `Target::Stack` only when `handover` is true and the method is in the route file; a refuse method still wins; a batch whose elements are all `Stack` goes to `Stack` of the first element's backend only if they share it, otherwise mixed batches are Task 3's.

- [ ] **Step 1: Tests (fail first):** `with_handover_a_camera_method_routes_to_stack_and_a_view_method_to_view`; `without_handover_every_method_routes_exactly_as_before` (table-driven over all methods of the shipped route file plus a sample of system and stock methods, comparing with `target(text, false)`); `a_refused_method_is_never_sent_to_a_daemon`; `a_missing_or_malformed_route_file_sends_nothing_to_stack` (warns once); `config_reads_the_new_keys_and_defaults`.
- [ ] **Step 2: Run:** expected FAIL.
- [ ] **Step 3: Implement** the signatures above; keep `Routes::target` callers compiling by passing `false` until Task 3.
- [ ] **Step 4: Run** `cargo test -p freestar-front`: PASS, clippy clean.
- [ ] **Step 5: Commit.**

### Task 3: The backend client and dispatch for `Stack`

**Files:**
- Create: `daemons/front/src/backend.rs`; Modify: `dispatch.rs`, `net.rs`, `session.rs`; Test: `daemons/front/tests/stack_backend.rs` (a new integration test using a fake Unix daemon), `dispatch_tests.rs`

**Interfaces:**
- `backend.rs`: `pub fn call(socket: &Path, method: &str, params: &Value, timeout: Duration) -> Result<Value, BackendError>` (connect, write one JSON line `{"id":0,"method","params"}`, read one line, parse); `pub enum BackendError { Unreachable, Timeout, Bad }`; `pub fn to_client(reply: &Value, client_id: &Value, method: &str) -> (String, Vec<String>)`: the stock-shaped reply line with the client's id restored (`jsonrpc`, `method`, `result`, `code`, `error` kept), and any `events` the daemon attached, each as its own event line.
- `Dispatch` gains `fn stack_bound(&self, ...)` that spawns a thread per request (never under the dispatch lock), calls `backend::call`, and hands the lines back as `Act::Deliver`. `BackendError` maps to stock's `fail to operate` reply (code 207, error text `camera service unavailable`). Config timeout 8 s (stackd reads for 5 s).
- A batch containing any `Stack` request is split: each element is sent to its own target in order and the reply array is assembled in order; the batch reply goes out when the last element is answered.

- [ ] **Step 1: Tests (fail first)** with a fake daemon thread on a temp Unix socket and a fake stock on TCP: `a_camera_request_is_answered_by_the_daemon_with_the_clients_id` (ids: `1`, `"abc"`, `18446744073709551615`, `null`, missing); `a_daemon_that_is_down_gives_the_stock_error_and_the_next_request_still_works`; `a_slow_daemon_does_not_block_another_request_on_the_same_client` (daemon sleeps 2 s; a `test_connection` to stock is answered inside 500 ms); `a_batch_with_a_camera_and_a_stock_method_is_answered_in_order`; `attached_events_follow_the_reply`; `nothing_is_logged_with_a_body` (capture stderr, search for a marker string in the request).
- [ ] **Step 2: Run:** expected FAIL.
- [ ] **Step 3: Implement** as specified; one thread per request, joined at client close.
- [ ] **Step 4: Run** crate tests and clippy: PASS.
- [ ] **Step 5: Commit.**

### Task 4: The event pump

**Files:**
- Create: `daemons/front/src/events.rs`; Modify: `net.rs`, `main.rs`, `session.rs` (delivery path); Test: `daemons/front/tests/events.rs`

**Interfaces:**
- `pub struct Pump` with `Pump::start(stack: PathBuf, view: PathBuf, flag: PathBuf, every: Duration) -> Arc<Pump>`, `pub fn subscribe(&self) -> (SubscriberId, std::sync::mpsc::Receiver<String>)`, `pub fn unsubscribe(&self, id: SubscriberId)`.
- The thread polls `poll_events` on both sockets every `every` (default 250 ms) only while the flag file exists; each returned event object is serialised once and sent to every subscriber's channel. A daemon that is down is skipped without noise (one warn per outage). Events carry no `id`, so `ClientSession::from_upstream` already treats them as broadcasts; each connected client's reader forwards its receiver's lines through `Dispatch::deliver_event`.

- [ ] **Step 1: Tests (fail first):** `an_event_reaches_every_connected_client_once`; `a_client_that_connects_later_gets_no_old_events`; `a_client_that_leaves_stops_receiving_and_the_pump_goes_on`; `with_the_flag_removed_the_pump_does_not_poll` (the fake daemon counts polls); `a_daemon_that_restarts_is_picked_up_again`; `events_from_both_daemons_keep_their_order_within_each`.
- [ ] **Step 2: Run:** expected FAIL. **Step 3: Implement.** **Step 4: Run** tests and clippy: PASS. **Step 5: Commit.**

### Task 5: State merging for `get_view_state` and `get_device_state`

**Files:**
- Modify: `daemons/front/src/backend.rs` (or a new `merge.rs`), `dispatch.rs`; Test: `daemons/front/tests/merge.rs`

**Interfaces:**
- `pub fn merge_view_state(stock: Value, stack: Value, view: Value) -> Value`: the stock reply with the `result.Stack` and `result.View` members replaced by the daemons' `get_stack_state` and `get_view_state` results (the stack daemon's `Stack` object and the view daemon's view object); every other member of stock's reply untouched; if either daemon is down, stock's members stay and nothing is invented.
- In handover mode `get_view_state` goes to stock and to both daemons; the reply is merged. `get_device_state` is left to stock except that its `focuser` member is not touched.

- [ ] **Step 1: Tests (fail first):** `stack_and_view_members_come_from_the_daemons_and_the_rest_from_stock`; `a_down_daemon_leaves_stocks_member`; `the_merge_does_not_change_key_order_or_other_members`; `without_handover_get_view_state_is_stocks_alone`.
- [ ] **Step 2-5:** run (FAIL), implement, run (PASS, clippy), commit.

### Task 6: viewd as a service and the 4800 redirect

**Files:**
- Create: `os/overlay/etc/systemd/system/freestar-viewd.service`, `os/overlay/usr/lib/freestar/view-redirect.sh`; Modify: `os/build.sh`; Test: `tools/tests/test_handover_wiring.py`

**Interfaces:**
- `freestar-viewd.service`: `Requires=freestar-camerad.service`, `After=freestar-camerad.service freestar-stackd.service`; `ExecStart=/usr/lib/freestar/freestar-viewd --listen 127.0.0.1:4810`; no `[Install]` (started only by the hand-over); `ExecStartPost=+/usr/lib/freestar/view-redirect.sh add`, `ExecStopPost=+/usr/lib/freestar/view-redirect.sh del`.
- `view-redirect.sh add|del`: the same shape and idempotence as `front-redirect.sh`, for outside TCP 4800 to 4810; loopback 4800 stays stock's.

- [ ] **Step 1: Tests (fail first):** the unit has the two redirect hooks and no `[Install]`; `view-redirect.sh` run against a fake `iptables-legacy` (as `front-redirect.sh`'s test does) adds once and deletes once and is idempotent; `build.sh` installs the binary and the unit.
- [ ] **Step 2-5:** run (FAIL), write, run (PASS), commit.

### Task 7: The switch

**Files:**
- Create: `os/overlay/usr/lib/freestar/freestar-handover`, `os/overlay/etc/systemd/system/freestar-handover.service`; Modify: `os/overlay/usr/lib/freestar/stock-world.sh`; Test: `tools/tests/test_handover_wiring.py`

**Interfaces:**
- `handover.sh on|off|status` (at `/usr/lib/freestar/`): `on` creates `/home/pi/freestar/camera-handover` and writes `/run/systemd/system/freestar-camerad.service.d/handover.conf` containing `[Unit]` and an empty `Conflicts=` (which clears the list); `off` removes both and runs `systemctl daemon-reload`, then stops viewd, stackd and camerad. `status` prints `on` or `off` and the three units' states.
- `stock-world.sh`: `copy_dev` and `refresh-dev` skip `video*`, `media*`, `v4l`, `v4l-subdev*` when the flag file exists (flag path overridable by `HANDOVER_FLAG` for tests).
- `freestar-handover.service` (`WantedBy=multi-user.target`, `ConditionPathExists=` the flag, oneshot, `RemainAfterExit`): recreates the drop-in at boot, `After=freestar-stock-world.service`, then starts camerad, stackd and viewd. Never ordered before the stock world: stock starts camera-less first.

- [ ] **Step 1: Tests (fail first):** `copy_dev` with a fake `HOSTDEV` holding `video0`, `media1`, `v4l-subdev3`, `null`: with the flag, only `null` is copied; without it, all four. `/usr/lib/freestar/handover.sh on` then `off` in a temp root leaves no flag and no drop-in (idempotent both ways); the drop-in text is exactly the two lines; `on` is refused (exit 1, message) when `/home/pi/freestar/enabled` is absent or the release is unconfirmed (`pending` present).
- [ ] **Step 2-5:** run (FAIL), implement, run (PASS), commit.

### Task 8: A protocol client and the end-to-end host test

**Files:**
- Create: `tools/validation/app_session.py`, `daemons/front/tests/handover_e2e.rs`

**Interfaces:**
- `app_session.py HOST --key PEM [--steps NAME,...]`: connects to 4705 with the signed handshake (as `daemons/front` tests do, using the key given), then runs named steps and prints one JSON line per step with only codes and counts: `connect`, `status` (`test_connection`, `get_view_state`), `view` (`iscope_start_view`, read N frames from 4800, `iscope_stop_view`), `stack` (`iscope_start_stack` with `restart`, poll events until `Stack` working, `get_stack_state`, `iscope_stop_stack`), `dark` (`start_create_dark` 1 frame), `events` (collect events for N seconds). It never sends a slew, park or setting write.
- `handover_e2e.rs`: starts a fake stock, a fake stack and view daemon, the front with the flag, and drives the same steps as the Rust client; asserts the whole path including events and the merged state.

- [ ] **Step 1: Write `handover_e2e.rs` first; run: FAIL. Step 2: write `app_session.py` with `--selftest` against a local fake. Step 3: run both: PASS, clippy. Step 4: Commit.**

### Task 9: Proof on the unit, indoors

**Files:**
- Create: `docs/validation/handover-on-unit.md`; Modify: `docs/STATUS.md`, `docs/research/deferred.md`, `docs/validation/night-tests.md`

- [ ] **Step 1: Release.** Regenerate the initramfs from `os/initramfs/init`, build the kernel only if a kernel patch changed (none here: reuse `out/p3i/zImage`), then `make root`, `make package`, `make verify`, `make install UNIT=...`; wait for `CONFIRMED`.
- [ ] **Step 2: Off is unchanged.** With the flag off, run `app_session.py --steps connect,status` and a stock getter by hand; compare with the same on release 372's behaviour (the earlier captured replies' shapes).
- [ ] **Step 3: On, camera-less.** `/usr/lib/freestar/handover.sh on`; check stock-world has no camera nodes, camerad/stackd/viewd are active, the stock imager PID is stable for 120 s, and `app_session.py --steps connect,status,view,stack,dark,events` passes with the wheel closed. Record frame counts, event names seen and the merged state's shape.
- [ ] **Step 4: Motion with stock camera-less (needs the owner's permission for the motion).** With the mount clear, one small `scope_move_to_horizon`-class move away from windows or one park via the front, and a wheel move 1 to 0 to 1, each checked by the position stock reports. Record whether stock refuses either without a camera.
- [ ] **Step 5: Off again.** `/usr/lib/freestar/handover.sh off`; stock-world restarted with the camera nodes; `status` shows `off`; wheel open.
- [ ] **Step 6: Write the evidence, update STATUS (4z row, installed release), `deferred.md` (what stayed open), `night-tests.md` (what needs stars). Commit.**

### Task 10: The first app run checklist

**Files:**
- Create: `docs/validation/app-run.md`

- [ ] **Step 1: Write the checklist** for the owner-present run: confirm the updater refuses a ZWO package on this boot (read the refusal test from `docs/validation/updates.md`; do not send one); `/usr/lib/freestar/handover.sh on`; the owner connects the app and starts live view and a stack on the dark field; what to read from the unit during it (event counts, frame counters, metrics on 9479); abort and rollback (`/usr/lib/freestar/handover.sh off`, then `sudo freestar stock` if anything looks wrong); what the app must never be asked to do (update firmware).
- [ ] **Step 2: Commit.** The run itself is the owner's; its record goes in `app-run.md` afterwards.

---

## Self-review

- **Spec coverage:** parts 1 (Tasks 2, 3), 2 (4), 3 (6), 4 (5), 5 (1), 6 (7), 7 (6, 7) are covered; the proof ladder is Tasks 8 to 10; the retirement order is not a task here (each later group gets its own plan, per the spec).
- **Types:** `Backend`, `Target::Stack(Backend)`, `Routes::target(text, handover)`, `backend::call`, `backend::to_client`, `Pump::start/subscribe/unsubscribe`, `merge_view_state` are named once and used with the same signatures later.
- **Proportion:** each task names its tests and signatures; bodies are left to the implementer.
