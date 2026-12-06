# Freestar updater daemon Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Rust daemon, `freestar-updater`, that serves ZWO's updater protocol on TCP 4350/4361, hands a Freestar release to the existing gate and installer, and refuses ZWO packages.

**Architecture:** A std-only-networking Rust crate (blocking sockets, a thread per connection, no async runtime) split into a pure protocol layer (parse request, build reply, validate `begin_recv`), a receive pipeline (stream to a staging file, count, MD5, size cap, idle timeout) and a server (limits, per-IP events). It never parses a package: it runs `freestar install --check PKG`, then `freestar install PKG --no-reboot`, then reboots. The unit starts before `freestar-stock-world`, so it holds the ports first.

**Tech Stack:** Rust (stable, pinned in `rust-toolchain.toml`), crates `serde_json` and `md-5` (vendored), dev-crate `jsonschema`; Python 3 / pytest for the CLI flag and wiring tests; Docker cross build for `armv7-unknown-linux-gnueabihf`; systemd.

**Spec:** `docs/superpowers/specs/2026-12-06-updater-daemon-design.md`. Wire facts: `/Users/bguthro/dev/seestar-spec/spec/updater/index.md` and `catalog/updater/` (CC0). Clean room: read nothing under `seestar-api-research`, no ZWO binary or script.

## Global Constraints

- Behaviour comes from `seestar-spec` only; each handler carries a comment citing its rule (`// R5a`).
- Ports 4350 (JSON, device lines end CRLF, requests LF or CRLF) and 4361 (raw bytes). At most 2 connections per port (a third is accepted and closed at once); 15 s without data closes a connection; a receive idle for 10 s ends.
- Greeting on 4350: `{"Event":"Version","Timestamp":"<s.ns>","name":"ASI AIR updater"}` (R2).
- Error codes: 100 no usable `method`; 103 unknown method (this includes `trigger_test_crash` and every `ota_*`); 102 bad `file_name` or `file_len` over the cap; 1 "expected param"; 107 params not an object; 524 busy or no 4361 connection; 258 cannot create the file.
- `file_name`: letters, digits, `-`, `_`, at most 255 bytes. `file_len` JSON integer, >0, at most `MAX_PACKAGE` = 416 MiB (`gate.py`). `run_update` JSON `true`/`false` only.
- Replies: `{"jsonrpc":"2.0","Timestamp":..,"method":..,"result":0,"code":0,"id":..}`; errors: `{"jsonrpc":"2.0","Timestamp":..,"method":..,"error":"<text>","code":N,"id":..}`.
- Events (`Receive {state}`, `Update {state, desc, error?, code?}`) carry `route: []` and go only to 4350 connections from the requester's IP.
- Never write p1 or OTP; p3 and p6 only through `freestar install`. The staging file lives under `/run/freestar/system/upload/`, never `/tmp`, and is removed in every outcome.
- No ZWO file is patched, hidden or read. No home paths or serials in committed docs.
- Commit directly to main. Every commit ends with:
  `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` and
  `Claude-Session: https://claude.ai/code/session_01VrJF2bf1Rxr9UmxmVEEKmF`.
- Scope work (Task 7) needs the owner present; ask before any reboot.

## Review Focus

- A client that opens 4361 and sends nothing, or sends fewer bytes than `file_len` then stalls: the receive ends at 10 s with `Receive` `recv timeout`, the staging file is gone, the slot is free (Task 3 test).
- More bytes than `file_len` on 4361: only `file_len` are kept; the rest are discarded and the transfer still completes (Task 3 test).
- `begin_recv` twice, or from two clients: the second gets 524 and the first is undisturbed (Task 4 test).
- A request line of 10 MB with no newline on 4350: the connection is closed at a fixed line limit (64 KiB), memory stays bounded (Task 2 test).
- The installer fails or `freestar` is missing: the client gets `Update fail`, the unit does **not** reboot, the staging file is removed (Task 4 test).

## File Structure

- `os/update/freestar_update/cli.py` — add `install --check` (Task 1).
- `daemons/updater/Cargo.toml`, `rust-toolchain.toml`, `Cargo.lock`, `vendor/` — crate and pinned deps (Task 2, 6).
- `daemons/updater/src/protocol.rs` — request parse, reply/event builders, `begin_recv` validation. Pure.
- `daemons/updater/src/receive.rs` — upload sink: size, MD5, idle, staging file. Pure over `Read`.
- `daemons/updater/src/install.rs` — `Installer` trait and `CommandInstaller` (runs `freestar`).
- `daemons/updater/src/server.rs` — listeners, limits, sessions, event routing.
- `daemons/updater/src/main.rs` — arguments (`--control-port`, `--upload-port`, `--staging`, `--freestar`) and start.
- `daemons/updater/tests/` — `server.rs` (loopback integration with a fake `freestar`), `schemas.rs` (conformance).
- `daemons/updater/spec/` — vendored copy of `catalog/updater`, `catalog/common`, `REVISION` (seestar-spec commit).
- `os/overlay/etc/systemd/system/freestar-updater.service`, `os/Dockerfile`, `os/build.sh`, `os/README.md`, `tools/tests/test_updater_daemon_wiring.py`.

---

### Task 1: `freestar install --check PKG`

**Files:**
- Modify: `os/update/freestar_update/cli.py` (the `install` parser and branch)
- Test: `tools/tests/test_freestar_cli.py`

**Interfaces:**
- Produces: `freestar install PKG --check` prints exactly one line `freestar <reason>` / `zwo <reason>` / `invalid <reason>` (kind, space, gate reason), exits 0 for `freestar`, 1 for the others, writes nothing outside a temporary work dir, does not take the update lock, does not reboot.

- [ ] **Step 1: Write failing tests** `test_install_check_accepts_a_release`, `test_install_check_names_a_zwo_package_and_exits_1`, `test_install_check_touches_no_state` (state dir byte-identical before and after; no `log` line), `test_install_check_invalid_package`. Reuse the existing release-fixture helpers in that file.
- [ ] **Step 2:** `cd tools && uv run pytest tests/test_freestar_cli.py -q -k check`. Expected: FAIL (`unrecognized arguments: --check`).
- [ ] **Step 3: Implement** `check_package(pkg: Path, pub: Path) -> int` in `cli.py` (gate in a `tempfile.mkdtemp` under `sysdir/staging`'s parent, removed after) and wire `--check` before the `critical(lock)` branch.
- [ ] **Step 4:** the same command. Expected: PASS; then the whole suite `uv run pytest -q`, expected all pass.
- [ ] **Step 5: Commit** `feat(cli): install --check classifies a package without installing it`.

### Task 2: Crate and protocol layer

**Files:**
- Create: `daemons/updater/Cargo.toml` (bin `freestar-updater`, lib `freestar_updater`), `rust-toolchain.toml` (a stable release, pinned), `src/lib.rs`, `src/protocol.rs`
- Test: unit tests in `src/protocol.rs`

**Interfaces:**
- Produces:
  - `pub const MAX_LINE: usize = 64 * 1024; pub const MAX_PACKAGE: u64 = 416 * 1024 * 1024;`
  - `pub enum Parsed { Request(Request), Invalid { id: serde_json::Value } }`; `pub struct Request { pub id: Value, pub method: String, pub params: Option<Value> }`
  - `pub fn parse_line(line: &[u8]) -> Parsed` (no usable `method` → `Invalid`, replied 100 with the request's `id` or null)
  - `pub struct BeginRecv { pub file_name: String, pub file_len: u64, pub md5: String, pub run_update: bool }`; `pub fn parse_begin_recv(params: Option<&Value>) -> Result<BeginRecv, ProtoError>`; `pub struct ProtoError { pub code: i64, pub text: String }`
  - `pub fn reply_ok(method: &str, id: &Value, result: Value, ts: &str) -> String`, `pub fn reply_err(method: Option<&str>, id: &Value, e: &ProtoError, ts: &str) -> String`, `pub fn event(name: &str, members: serde_json::Map<String, Value>, ts: &str) -> String`, `pub fn greeting(ts: &str) -> String` (all end `\r\n`)
  - `pub fn timestamp() -> String` (`"<secs>.<nanos 9 digits>"`)

- [ ] **Step 1: Write failing tests** pinning: greeting bytes exactly as R2 (with a fixed ts); `test_connection` reply result `"server connected!"`; `parse_begin_recv` accepts object and one-element array; rejects float `file_len` ("expected param", 1), `file_len` 0 (1), empty `file_name` (1), `file_name` with `..`, `/`, a dot start or 256 bytes (102), `file_len` > `MAX_PACKAGE` (102), `run_update` `1` treated as false; params absent (107); `parse_line` of `{}` , of non-JSON, and of an id-bearing request without `method` → `Invalid` (100); a line over `MAX_LINE` is the caller's job (Task 4) but `parse_line` itself returns `Invalid` for it.
- [ ] **Step 2:** `cd daemons/updater && cargo test`. Expected: FAIL to compile (functions missing).
- [ ] **Step 3: Implement** the above with `serde_json`. Cite R-rules in comments.
- [ ] **Step 4:** `cargo test`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(updater): protocol layer from seestar-spec`.

### Task 3: Receive pipeline

**Files:**
- Create: `daemons/updater/src/receive.rs`
- Test: unit tests in the file

**Interfaces:**
- Consumes: `BeginRecv` (Task 2).
- Produces:
  - `pub enum RecvOutcome { Complete { path: PathBuf }, Failed(&'static str) }` where the failure strings are exactly `"recv timeout"`, `"recv interrupted"`, `"md5 verify_fail"` (R7a).
  - `pub fn receive<R: Read>(src: &mut R, b: &BeginRecv, staging: &Path, idle: Duration) -> RecvOutcome` — reads at most `b.file_len` bytes into `staging/<file_name>` (created 0600, `O_EXCL`), hashing as it goes; extra bytes are not read into the file; on a read timeout of `idle` → `recv timeout`; EOF before `file_len` → `recv interrupted`; MD5 mismatch (case-insensitive hex) → `md5 verify_fail`. On every `Failed` the file is removed.

- [ ] **Step 1: Write failing tests** with an in-memory reader and a reader that errors `TimedOut`/`WouldBlock` after N bytes: good upload (path exists, bytes equal); short then EOF; short then stall (use a 50 ms `idle`); wrong MD5 (file removed); trailing extra bytes ignored; staging file pre-existing → `Failed("recv interrupted")` is wrong, so expect a distinct `Failed("fail to create file")` (maps to 258).
- [ ] **Step 2:** `cargo test receive`. Expected: FAIL.
- [ ] **Step 3: Implement** `receive` (fixed 64 KiB buffer). Add `md-5` to `Cargo.toml`.
- [ ] **Step 4:** `cargo test`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(updater): upload receive with size, MD5 and idle limits`.

### Task 4: Installer and server

**Files:**
- Create: `daemons/updater/src/install.rs`, `src/server.rs`, `src/main.rs`
- Test: `daemons/updater/tests/server.rs`

**Interfaces:**
- Consumes: Tasks 2 and 3.
- Produces:
  - `pub enum Verdict { Freestar, Refused(String) }`
  - `pub trait Installer: Send + Sync { fn check(&self, pkg: &Path) -> Verdict; fn install(&self, pkg: &Path) -> Result<(), String>; fn reboot(&self); }`
  - `pub struct CommandInstaller { pub freestar: PathBuf }` — `check` runs `freestar install PKG --check` and parses the first word; `install` runs `freestar install PKG --no-reboot`, stderr text is the error; `reboot` runs `systemctl reboot`.
  - `pub struct Config { pub control: SocketAddr, pub upload: SocketAddr, pub staging: PathBuf, pub idle_conn: Duration /*15s*/, pub idle_recv: Duration /*10s*/ }`
  - `pub fn serve(cfg: Config, inst: Arc<dyn Installer>) -> io::Result<Handle>` where `Handle { pub control_addr: SocketAddr, pub upload_addr: SocketAddr, pub fn stop(self) }` (bind port 0 in tests).
  - Session rules: a `begin_recv` is accepted only if the same IP has a 4361 connection, no receive/install is active (else 524), and the 4361 connection then reads the upload. After `Complete`: send `Receive complete`; `check`; `Refused` → `Update fail` (`desc` `error`, `code` 525, `error` = reason), file removed; `Freestar` → `Update working "copy file"`, `"write disk"`, `install`, then `"restart server"`, `reboot`. `Failed(s)` → `Receive {state: s}` and `Update fail` with code 201 / 204 / 525 per R7a.

- [ ] **Step 1: Write failing integration tests** with a `FakeInstaller` (records calls; configurable verdict/failure) over loopback with short timeouts: greeting on connect; `test_connection`; unknown method 103; garbage line 100; 3rd connection closed; idle 15 s (use a 200 ms config) closes; full good upload → `Receive complete`, `Update working copy file`, `write disk`, `restart server`, `reboot` called once, staging empty; ZWO package → `Update fail`, no `install`/`reboot` call; install failure → `Update fail`, no reboot; second `begin_recv` while one is active → 524; `begin_recv` with no 4361 connection → 524; events reach a second 4350 connection from the same IP and none from another IP (bind a second loopback address where available, else unit-test the router); an over-long line (> `MAX_LINE`) closes the connection; `stop_recv` replies result 0 even when nothing is receiving.
- [ ] **Step 2:** `cargo test --test server`. Expected: FAIL.
- [ ] **Step 3: Implement** `serve` with `std::net`, a thread per connection, a shared `Mutex<State>` (active receive owner IP, per-port connection counts, 4350 writers by IP). `main.rs` parses `--control-port` (4350), `--upload-port` (4361), `--staging`, `--freestar` and logs to stderr (the journal).
- [ ] **Step 4:** `cargo test`. Expected: all PASS; `cargo clippy -- -D warnings` clean.
- [ ] **Step 5: Commit** `feat(updater): the server, the installer bridge and loopback tests`.

### Task 5: Schema conformance

**Files:**
- Create: `daemons/updater/spec/` (copy of `catalog/updater`, `catalog/common`; `REVISION` holding the seestar-spec commit and the path it was copied from), `daemons/updater/tests/schemas.rs`
- Modify: `daemons/updater/Cargo.toml` (dev-dependency `jsonschema`, `serde_yaml`)

**Interfaces:**
- Consumes: `protocol::{reply_ok, reply_err, event, greeting}`.

- [ ] **Step 1: Write failing test** `replies_and_events_match_the_catalog`: build each reply (`test_connection`, `begin_recv`, `stop_recv`), an error reply, `Receive`, `Update` (working and fail) and the greeting; validate each against its catalog schema (`reply_success`, `reply_error`, event `payload`); validate `BeginRecvParams` against accepted inputs from Task 2.
- [ ] **Step 2:** `cargo test --test schemas`. Expected: FAIL (no spec copy yet or a mismatch).
- [ ] **Step 3:** copy the spec files (CC0; keep its `LICENSE` text in `spec/`), fix any mismatch **in our builders**, never in the copy. If a schema is ambiguous, record it in the design's open questions instead of guessing.
- [ ] **Step 4:** `cargo test`. Expected: PASS.
- [ ] **Step 5: Commit** `test(updater): replies and events validate against the vendored seestar-spec catalog`.

### Task 6: Build, image and unit

**Files:**
- Modify: `os/Dockerfile`, `os/build.sh`, `os/README.md`
- Create: `os/overlay/etc/systemd/system/freestar-updater.service`, `daemons/updater/vendor/` (via `cargo vendor`), `daemons/updater/.cargo/config.toml` (vendored source, armv7 linker `arm-linux-gnueabihf-gcc`)
- Test: `tools/tests/test_updater_daemon_wiring.py`

**Interfaces:**
- Consumes: the binary `freestar-updater`.
- Produces: `/usr/lib/freestar/freestar-updater` in the root image; `freestar-updater.service` enabled, `Before=freestar-stock-world.service`, `After=home-pi.mount network.target`, `ExecStart=/usr/lib/freestar/freestar-updater --staging /run/freestar/system/upload --freestar /usr/bin/freestar`, `Restart=on-failure`, `User=root`.

- [ ] **Step 1: Write failing tests** `test_unit_orders_before_the_stock_world`, `test_unit_is_enabled_in_the_image`, `test_build_installs_the_binary`, `test_binary_is_cross_built_offline` (Dockerfile has the armv7 target and `gcc-arm-linux-gnueabihf`; build uses `--frozen --offline`), `test_readme_documents_the_daemon`.
- [ ] **Step 2:** `cd tools && uv run pytest tests/test_updater_daemon_wiring.py -q`. Expected: FAIL.
- [ ] **Step 3: Implement.** Dockerfile: add `rustup`-pinned toolchain from `rust-toolchain.toml` and the cross gcc; `build.sh` builds with `cargo build --release --frozen --offline --target armv7-unknown-linux-gnueabihf` from the read-only mount into `/build`, copies and `chmod 0755` the binary, enables the unit. `os/check-reproducible.sh` must still pass (two builds, equal sha256) — run it.
- [ ] **Step 4:** the wiring tests PASS; whole suite green; a real `os/build.sh out/p2 out/os-u` succeeds and `unsquashfs -ll` shows the binary and the enabled unit; `file` on the extracted binary says `ARM, EABI5`.
- [ ] **Step 5: Commit** `feat(os): build and start freestar-updater before the stock world`.

### Task 7: On-unit validation (owner present; not part of the automated run)

**Files:**
- Create: `docs/superpowers/plans/2026-12-06-updater-daemon-on-unit.md` (a test plan like the P3 one) and results in `docs/validation/updates.md`.

- [ ] **Step 1:** write the test plan: state check first (`findmnt /`), build and sign the next release (`v0.3.1`), install it with the real path, arm one boot.
- [ ] **Step 2 (with the owner):** observe bind-first (`ss -ltnp` shows ours on 4350/4361; what ZWO's script does when its updater cannot bind: log lines, CPU); the firmware number from a passive read of 4700 if the owner agrees.
- [ ] **Step 3 (with the owner):** upload a signed Freestar package with an `install_firmware.py`-style client over 4350/4361 end to end; expect `pending`, reboot, confirm. Then a ZWO-format dummy package: expect refusal and no state change. Never a real ZWO firmware upload.
- [ ] **Step 4:** record results (OBSERVED, dated), including any divergence from the spec as a finding for its maintainers; commit.

## Self-review notes

- Spec coverage: G1 Tasks 2–4; G2 Task 4; G3 Task 4; G4 Task 6; G5 file layout; §5.4 safety Tasks 3–4; §6 testing Tasks 2–5, 7; §7 changes Tasks 1, 6; open questions Task 7.
- Types: `BeginRecv`, `RecvOutcome`, `Verdict`, `Installer`, `Config` are defined in the task that produces them and used by name later.
- Deferred by design: `ota_*` methods, mount-firmware markers, parity oracle run.
