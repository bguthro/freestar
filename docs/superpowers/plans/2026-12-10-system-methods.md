# Stage 1: system methods answered by Freestar — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A new daemon, `freestar-system`, answers the imager's system, power, time and location methods (the network group stays with stock). `freestar-front` routes those methods to it, writes through to the stock imager where the stock imager still uses the state, and falls back to stock when the daemon is down.

**Architecture:** A committed classification file is the contract. Every in-scope method appears with its disposition, reply shape, owned members, events and rights. The front reads it to route. The daemon reads it to dispatch and refuse. The parity harness reads it to compare against the live stock imager. A socket-activated root helper runs the few root verbs.

**Tech Stack:** Rust 1.94.1 (pinned; std threads, `serde_json`), crates from crates.io with `Cargo.lock` and `--locked`; POSIX sh for the root helper; Python 3 and pytest for wiring and parity tests; systemd on Debian 13 armhf.

**Spec:** `docs/superpowers/specs/2026-12-10-system-methods-design.md` (approved 2026-12-10). Background: `docs/superpowers/specs/2026-12-10-front-daemon-design.md`, `docs/validation/front-on-unit.md`, `docs/validation/imager-request-surface.md`.

## Global Constraints

- **Dispositions.** Exactly five: `answer`, `write_through`, `refuse`, `stock`, `front`. A method missing from the classification goes to stock.
- **Network group stays `stock`.** That is `pi_station_*`, `pi_set_ap`, `pi_get_ap*`, `pi_set_5g`, `set_wifi_country`, `check_internet`, `remote_*` and `pi_encrypt`. No `enc1:` decryption anywhere.
- **Write-through order is stock first.**
  - The front sends the client's request to stock and waits up to 10 s.
  - If stock replies with a non-zero `code`, or times out, the client gets stock's reply (on a timeout, the stock error shape with code 500 and error `"timeout"`), and `freestar-system` gets nothing.
  - On code 0, the front sends the request to `freestar-system`, and the client gets its reply.
- **`set_setting` and `reset_setting*` go to Freestar only when every member is owned.** Every member of `params` must be in that method's `owned_members`. Otherwise the whole request goes to stock, and so does any request with `guest_mode`, `master_cli` or a `cli_*` member.
- **If `freestar-system` is down,** meaning connect refused or the connection lost, every method routes to stock. Units are joined with `Wants=`, never `Requires=`.
- **The daemon listens on `127.0.0.1:4706` only.** It speaks the stock line protocol: plain JSON plus CRLF, one request object per line, replies in the stock shape. Members come in the order `jsonrpc`, `Timestamp`, `method`, `result` or `error`, `code`, `id`, exactly as `daemons/guider/src/protocol.rs` writes them.
- **State.**
  - Freestar-only values live in `/home/pi/freestar/system.json`. It is written atomically (temp file in the same folder, fsync, rename), mode 0600.
  - Write-through values are re-read from stock at every start, before READY. Stock is the source of truth while it runs.
- **Root helper.** `freestar-system-helper.socket` listens on `/run/freestar-system-helper.sock` (SocketUser=pi, SocketMode=0600, Accept=yes). The service runs as root and reads one line naming a verb. The verbs are `reboot` (`systemctl reboot`) and `poweroff` (`systemctl poweroff`), plus any the classification proves need root, each by ruling. It never takes a free string.
- **Front switch-back.** `front.json` gets an optional `"to_stock": [<method or "group:<name>">...]`. It applies when the front starts.
- **Paths.** The classification is `daemons/system/classification.json`, installed to `/usr/share/freestar/system-classification.json`. Its `"version": 1` must match on both readers, or the front routes everything to stock and logs once.
- **Logging.** Never log request or reply bodies; log method names, ids, codes, sizes and outcomes. No ZWO code or captures go in the repo. Decompiled output is read for names, members, codes and side effects only.
- **Crates and units.**
  - Crates follow `daemons/guider`: the release profile (`opt-level = "s"`, `lto`, `codegen-units = 1`, `panic = "abort"`, `strip`), `license = "GPL-3.0-or-later"`, toolchain 1.94.1, and its `.cargo/config.toml`.
  - Units follow `freestar-guider.service`: Type=notify, User=pi, NoNewPrivileges, ProtectSystem=full, Restart=always, RestartSec=2, StartLimitIntervalSec=0, and the log rate limits.
- **Commits.** Commit straight to main. Every commit ends with:
  `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` and `Claude-Session: https://claude.ai/code/session_01VrJF2bf1Rxr9UmxmVEEKmF`.

## Review Focus

1. **A client reuses an id while that id's write-through is in flight at stock.** The stock reply must go to the right place: either the write-through gate or the client, never both and never swapped. Pinned in Task 2.
2. **`freestar-system` dies mid-request.** That client's pending request must get a stock error reply or be retried on stock, never left unanswered. Later requests go to stock. Pinned in Task 2.
3. **A batch that mixes routes.** It goes to stock whole, and a batch never splits across targets. Pinned in Task 2.
4. **The classification file is missing, malformed or the wrong version.** The front routes everything to stock and keeps working; the daemon refuses to start. Pinned in Tasks 2 and 3.
5. **The stock imager is not up yet when `freestar-system` starts** (boot ordering). Seeding retries until stock answers, without sending READY first and without crash-looping. Pinned in Task 3.

---

### Task 1: The classification

**Files:**
- Create: `daemons/system/classification.json`, `docs/validation/system-classification.md`, `tools/tests/test_system_classification.py`

**Interfaces:**
- Produces the contract file. Schema:
  ```json
  {"version": 1,
   "methods": {"<name>": {"group": "time|info|power|settings|location|system|network|factory",
       "disposition": "answer|write_through|refuse|stock|front",
       "reason": "<one line, required for stock and refuse>",
       "owned_members": ["..."],          // write_through only; [] means none owned
       "reply": {"result": "<json type or object of member→type>", "codes": [0, ...], "errors": {"<code>": "<text>"}},
       "events": ["<Event name emitted after it>"],
       "root": false,
       "probe": true}}}                    // false for anything with an effect (setters, power, refuse)
  ```

- [ ] **Step 1: Write the failing test** `tools/tests/test_system_classification.py`. It loads the file and asserts:
  - `version == 1`;
  - every name in the "network, power and system" and "time and location" tables of `docs/validation/imager-request-surface.md` is present;
  - every network-group name listed in Global Constraints is `stock`;
  - `format_emmc`, `factory_test_control`, `get_factory_test_state`, `popen`, `trigger_test_crash`, `reset_factory_focal_pos`, `start_demonstrate` and `stop_demonstrate` are `refuse`;
  - `get_verify_str` and `verify_client` are `front`;
  - every `stock` and `refuse` entry has a non-empty `reason`;
  - `owned_members` appears only on `write_through`;
  - no entry with an effect (setters, power, refuse) has `probe: true`;
  - `guest_mode`, `master_cli`, `cli_name` and `cli_uuid` appear in no `owned_members`.
- [ ] **Step 2: Run** `cd tools && uv run pytest -q tests/test_system_classification.py`. Expected: FAIL (file missing).
- [ ] **Step 3: Classify.** For each in-scope method, read its handler in `~/dev/firmware/unpacked/v3.5.0/iscope_decompiled/zwoair_imager` (unit firmware 10.03, imager v3.5.0). Record:
  - what it reads and writes;
  - whether imaging, tracking or solving later reads that state (if so, `write_through` or `stock`);
  - its reply members and types;
  - its codes and error texts;
  - the events it emits;
  - whether it needs root.

  For `set_setting` and `reset_setting*`, list each member and mark the ones only system code reads as owned. Confirm whether `pi_set_time` and the user location belong to `freestar-guider` (`docs/superpowers/specs/2026-12-08-guider-daemon-design.md`, line 31). If they do, they are `stock` with reason "guider method", since the guider already answers them behind the imager. A method whose classification is uncertain is `stock` with the uncertainty as its reason. Write `docs/validation/system-classification.md`: one table (method, disposition, reason, evidence as READ with the handler name) plus a list of the owned settings members.
- [ ] **Step 4: Run** the test. Expected: PASS.
- [ ] **Step 5: Commit** `docs(system): classify the stage 1 methods`.

### Task 2: Routing in the front

**Files:**
- Create: `daemons/front/src/route.rs`, `daemons/front/src/route_tests.rs`
- Modify: `daemons/front/src/net.rs`, `daemons/front/src/config.rs` (`to_stock`, `system` address 127.0.0.1:4706, classification path), `daemons/front/tests/blackbox.rs`, `daemons/front/README.md`

**Interfaces:**
- Consumes: the `ClientSession` and `Out` of the existing session. `Out::ToUpstream(text)` is the decrypted request text routing acts on.
- Produces:
  - `pub enum Target { Stock, System, WriteThrough }`;
  - `pub struct Routes`, with `pub fn load(path: &Path, to_stock: &[String]) -> Routes` (any error gives a table that routes everything to Stock, with one warning) and `pub fn target(&self, request_text: &str) -> Target`;
  - in `net.rs`, a per-client lazy connection to the system address, whose reader feeds `ClientSession::from_upstream` exactly as stock lines do.

- [ ] **Step 1: Write failing tests.**
  - `route_tests.rs`:
    - an `answer` method goes to System, `refuse` to System, `stock` and unknown methods to Stock;
    - a `write_through` request whose members are all owned goes to WriteThrough; one with an unowned or guest/master member goes to Stock;
    - a batch whose elements all share a target keeps it, and a mixed batch goes to Stock;
    - `to_stock` by name and by `group:` overrides the classification;
    - a missing, malformed or wrong-version file sends everything to Stock.
  - `blackbox.rs` (with a fake stock and a fake system on ephemeral ports):
    - `answer_method_is_served_by_system_and_sealed`;
    - `write_through_goes_to_stock_first_then_system` (assert the order the fakes received; the client gets the system reply);
    - `write_through_rejected_by_stock_returns_stock_error_and_skips_system`;
    - `write_through_stock_timeout_returns_500_timeout` (use a short test timeout through `ServeOptions`);
    - `system_down_routes_to_stock`;
    - `system_dies_mid_request_answers_from_stock` (Review Focus 2: resend the pending request to stock);
    - `reused_id_during_write_through_is_not_swapped` (Review Focus 1: the front holds a second request with an id already pending in a write-through until the first completes).
- [ ] **Step 2: Run** `cd daemons/front && cargo test`. Expected: the new tests fail.
- [ ] **Step 3: Implement.**
  - Route in `net.rs` where `ToUpstream` lines are written today.
  - Keep pending write-throughs keyed by the id's JSON text, and intercept stock replies with those ids before the session sees them.
  - Requests to System and to Stock keep their order per target.
- [ ] **Step 4: Run** `cargo test` and `cargo clippy --all-targets -- -D warnings`. Expected: pass, and the existing 58 tests still pass.
- [ ] **Step 5: Commit** `feat(front): route stage 1 methods to freestar-system, write-through and fallback`.

### Task 3: `freestar-system` daemon core

**Files:**
- Create: `daemons/system/{Cargo.toml,rust-toolchain.toml,.cargo/config.toml,src/lib.rs,src/main.rs,src/protocol.rs,src/classification.rs,src/state.rs,src/seed.rs,src/server.rs}` and `*_tests.rs` beside each, plus `daemons/system/tests/blackbox.rs` and `daemons/system/README.md`.

**Interfaces:**
- Consumes: the Task 1 file.
- Produces:
  - `pub trait Handler { fn call(&self, method: &str, params: Option<&Value>, ctx: &Ctx) -> Reply; }`;
  - `pub enum Reply { Ok(Value), Err { code: i64, error: String } }`;
  - `pub struct Ctx { pub state: Arc<Mutex<State>>, pub stock: StockClient, pub events: Broadcaster }` (Task 6 adds `pub helper: HelperClient`); `Broadcaster::send(event: Value)` writes one event line, in the stock event shape (`Event`, then `Timestamp`, then members), to every connected front link;
  - `pub fn register(name: &str, h: Box<dyn Handler>)` in a static table that `server.rs` dispatches on. An `answer` or `write_through` method with no registered handler replies `{code 103, error "not built"}`, the same as the guider for unbuilt methods; `refuse` gets the stock refusal from the classification;
  - `State::load(path) -> State` and `State::save(&self) -> io::Result<()>`;
  - `StockClient::call(method, params) -> Result<Value, StockError>` on loopback `127.0.0.1:4700`;
  - `seed::run(&StockClient, &mut State)`, which reads every write-through value through the matching stock getter named in the classification.

- [ ] **Step 1: Write failing tests:**
  - a reply has the stock member order and CRLF;
  - a `refuse` method gives its classification code and error;
  - an unbuilt method gives 103;
  - a method not in the classification gives the stock "method not found" shape (from the classification's `errors`);
  - `State` saves atomically (a crash between the temp write and the rename leaves the old file) with mode 0600;
  - seed retries while stock refuses connections and sends READY only after seeding (Review Focus 5; test via a hook for "ready" and a fake stock that starts late);
  - a missing or wrong-version classification makes `main` exit non-zero (Review Focus 4);
  - `Broadcaster::send` reaches every open connection;
  - the blackbox `serves_lines_on_loopback_only` test.
- [ ] **Step 2: Run** `cargo test`. Expected: fail.
- [ ] **Step 3: Implement**, modelled on `daemons/guider` (server loop, protocol helpers, config, `warn_once`, sdnotify READY after the bind and after the seed).
- [ ] **Step 4: Run** `cargo test`, `cargo clippy --all-targets -- -D warnings`. Expected: pass.
- [ ] **Step 5: Commit** `feat(system): daemon core, classification dispatch, state and seed`.

### Task 4: Answer handlers (time, info, system getters)

**Files:**
- Create: `daemons/system/src/handlers/{mod.rs,info.rs,time.rs,system.rs}` plus tests.

**Interfaces:** Consumes `Handler`, `Reply`, `Ctx` and `register` from Task 3.

- [ ] **Step 1: Write failing tests.** For every `answer` method with a non-empty `events` list in the classification, a test asserts the handler sends those events through `Broadcaster` after its reply (stock never sees the request, so stock will not send them). For every `answer` method in these groups, one test asserts that the reply's member set, member order, types and codes match the method's `reply` entry in the classification. Drive them from the file, so a new `answer` entry without a handler fails.
- [ ] **Step 2: Run** `cargo test handlers`. Expected: fail.
- [ ] **Step 3: Implement each handler from host facts only:**
  - `/proc`, `statvfs`, `/sys/class/power_supply`, `uname`;
  - the release from `freestar status` data under `/run/freestar/system`;
  - the time from the system clock.

  A value that only stock knows means the method was wrongly classified. Move it to `stock` with a ruling in the classification and its test, rather than calling stock from a handler.
- [ ] **Step 4: Run** `cargo test`, clippy. Expected: pass.
- [ ] **Step 5: Commit** `feat(system): time, info and system getters`.

### Task 5: Write-through handlers (settings, location, app settings)

**Files:**
- Create: `daemons/system/src/handlers/settings.rs`, `location.rs` plus tests.

**Interfaces:** Consumes Task 3 (`State`, `seed`) and the classification's `owned_members`.

- [ ] **Step 1: Write failing tests:**
  - each `write_through` setter stores only owned members, saves `State`, and returns the stock success shape;
  - the matching getter, when it is `answer`, returns the stored value;
  - after a restart, a value that seeding read from stock wins over a stale `system.json`;
  - an unowned member reaching the daemon (front bug) is refused with code 105, not stored.
- [ ] **Step 2: Run.** Expected: fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test`, clippy. Expected: pass.
- [ ] **Step 5: Commit** `feat(system): write-through settings, location and app settings`.

### Task 6: Root helper and power methods

**Files:**
- Create:
  - `os/overlay/usr/lib/freestar/system-helper.sh`, `tools/tests/test_system_helper.py`;
  - `os/overlay/etc/systemd/system/freestar-system-helper.socket` and `freestar-system-helper@.service`;
  - `daemons/system/src/helper.rs`, `daemons/system/src/handlers/power.rs` plus tests.

**Interfaces:** adds `pub helper: HelperClient` to `Ctx`; `HelperClient::run(verb: &str) -> Result<(), HelperError>` writes `verb\n` to `/run/freestar-system-helper.sock` and reads `ok` or `error <reason>`.

- [ ] **Step 1: Write failing tests:**
  - the helper script, run against fake `systemctl` on PATH, maps `reboot` and `poweroff` to `systemctl reboot` and `systemctl poweroff`, rejects any other line with `error unknown verb`, and never evaluates input (feed `reboot; touch /tmp/x` and assert no file appears);
  - `pi_reboot` and `pi_shutdown` reply in the stock shape before the verb runs (the reply must reach the client), then call the helper;
  - if Task 1 recorded a pre-action (for example parking the arm), the handler performs it through `StockClient` and waits for it first.
- [ ] **Step 2: Run** `cargo test power` and `cd tools && uv run pytest -q tests/test_system_helper.py`. Expected: fail.
- [ ] **Step 3: Implement.** The unit pair uses `Accept=yes`, `StandardInput=socket`, `StandardOutput=socket` and `User=root`; the script is `#!/bin/sh` with `set -u`, `read -r verb` and a `case` statement.
- [ ] **Step 4: Run** the tests again. Expected: pass.
- [ ] **Step 5: Commit** `feat(system): root helper and power methods`.

### Task 7: Units, build and wiring

**Files:**
- Create: `os/overlay/etc/systemd/system/freestar-system.service`, `tools/tests/test_system_daemon_wiring.py`
- Modify: `os/build.sh` (build, install, and the enable list, as for the guider; also install `daemons/system/classification.json` to `/usr/share/freestar/system-classification.json` mode 0644), `os/overlay/etc/systemd/system/freestar-front.service` (`Wants=freestar-system.service`, `After=freestar-system.service`), `daemons/README.md`

- [ ] **Step 1: Write failing wiring tests:**
  - the crate is locked and GPL with `panic = "abort"`;
  - the unit has Type=notify, User=pi, Restart=always, `After=freestar-stock-world.service`, no `Requires=` on the front or the system unit, and ExecStart `/usr/lib/freestar/freestar-system`;
  - the front unit `Wants` the system unit;
  - `build.sh` builds with `--locked`, installs the binary, the classification and the helper units, and enables `freestar-system.service` and `freestar-system-helper.socket`;
  - the helper socket has SocketUser=pi and SocketMode=0600;
  - no source line logs a request body.
- [ ] **Step 2: Run** `cd tools && uv run pytest -q tests/test_system_daemon_wiring.py`. Expected: fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the wiring tests and the whole `uv run pytest -q`. Expected: pass.
- [ ] **Step 5: Commit** `feat(system): units, image wiring and classification install`.

### Task 8: Parity harness

**Files:**
- Create: `tools/research/system_parity.py`, `tools/tests/test_system_parity.py`

**Interfaces:**
- `system_parity.py --host <ip> --stock-port <local tunnel port> --key <pem>` sends every `probe: true` method to stock (plain, through an SSH tunnel to the unit's loopback 4700) and to Freestar (outside 4700 through seestar_alp's `rpc_crypto`).
- It prints one line per method: `match`, or `diff <path>: <stock type> vs <freestar type>`. Values compare by type, except `code`, which compares by value.
- It never prints bodies.

- [ ] **Step 1: Write failing tests** using two in-process fakes:
  - identical shapes give `match`;
  - a missing member, a reordered member, a type change or a different `code` each give `diff` with the path;
  - `Timestamp` values that differ still match;
  - no output line contains a value from either body.
- [ ] **Step 2: Run** `cd tools && uv run pytest -q tests/test_system_parity.py`. Expected: fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: pass.
- [ ] **Step 5: Commit** `test(system): parity harness against the live stock imager`.

### Task 9: On the unit (owner present)

*Rewritten 2026-12-10 after the final review. Power stays with stock (Task 6 dropped), `get_setting` stays with stock, and Freestar answers only `test_connection`, `test`, `pi_get_time`, `need_reboot` and `get_power_supply`, plus the `set_setting` write-through for `lang` and `beep_volume`.*

**Files:**
- Create: `docs/validation/system-on-unit.md`
- Modify: `docs/research/imager-roadmap.md` (stage 1 row), `docs/research/deferred.md`

- [ ] **Step 1: Package and install.**
  - Build with `os/build.sh`, then package with `out/p3i/zImage`. Before uploading, confirm that zImage is the one inside the last confirmed release's saved boot image (memory: release kernel is p3i).
  - Ask the owner, then install with `freestar-upload` over a Freestar boot, and wait for `pending: no`.
  - Check:
    - `systemctl is-active freestar-system freestar-front`
    - `journalctl -u freestar-system` shows the seed, then READY
    - `systemctl is-system-running` reaches `running`
    - `/usr/share/freestar/system-classification.json` exists
- [ ] **Step 2: Parity. Preconditions are mandatory; without them a clean run means nothing.**
  - Preconditions:
    - `freestar-system` is active;
    - `front.json` has no `to_stock`;
    - the harness opens a fresh connection after any restart of either daemon;
    - the phone app is not holding a front slot.
  - Run `system_parity.py` against the unit (`ssh -L 14700:127.0.0.1:4700`).
  - Confirm in the front journal that the probes were routed to the system daemon.
  - Expected: all 5 probe methods match by value, as Fix 4 compares them, including `get_power_supply`'s error text and `pi_get_time`'s `time_zone` (this confirms the trailing-newline question).
  - Fix any diff, or move the method to `stock` by ruling, then run again.
- [ ] **Step 3: Write-through.** For `lang` and then `beep_volume`, each set to its current value, so nothing changes:
  - Send `set_setting` through 4700 and record the reply.
  - Send the same `set_setting` to stock on loopback and compare the reply shape and code with the 4700 reply. This reply is never probed, so this check stands in for parity.
  - Check that `/home/pi/freestar/system.json` holds the value and is mode 0600.
  - Send a value stock rejects, such as a wrong type. Stock's error reaches the client, and `system.json` is unchanged.
  - Restart `freestar-system`. The journal shows the seed, and stock's `get_setting` values match `system.json`.
  - Also confirm that `lang` and `beep_volume` are top-level members of stock's `get_setting` result, which is what the seed assumes.
- [ ] **Step 4: Refusals and batches.**
  - Send `get_factory_test_state` through 4700. Freestar refuses it: the stock imager gets nothing, as the stock journal or the front journal shows. Never send `popen` or `format_emmc`, even to test refusal.
  - Send a two-element batch of harmless methods to stock on loopback, to learn whether stock accepts batches at all. Record the result.
- [ ] **Step 5: Failure paths.**
  - `sudo systemctl stop freestar-system`. A fresh client still gets answers for every method, through stock.
  - `sudo systemctl start --no-block freestar-system`. The seed appears in the journal, and a fresh client is routed to the daemon again.
  - Set `to_stock: ["group:time"]` and restart the front. `pi_get_time` is answered by stock (front journal). Remove it and restart again.
  - `sudo systemctl mask freestar-system` and reboot. The front runs, everything goes to stock, and the release confirms. Then unmask and reboot. This is the rollback path the README documents.
- [ ] **Step 6: Write** `docs/validation/system-on-unit.md` (OBSERVED; shapes, codes and outcomes only, no values that could carry location). Update the roadmap's stage 1 row and the deferred list. Commit `docs(system): on-unit validation`.
