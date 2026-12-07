# freestar-discovery Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build `freestar-discovery`, the open responder for the phone app's LAN scan (UDP 4720, `scan_iscope`), host-tested, cross-built into the image, started before the stock world, with every reply field read from the host.

**Architecture:** A Rust crate `daemons/discovery/` laid out like `daemons/fileserver/` (pure `protocol.rs`, host reads in `host.rs`, UDP loop in `server.rs`, `main.rs`, loopback `tests/`, vendored CC0 `spec/`). Every source is read per request through a `Sources` trait so tests inject fakes. Model identity is data (`models.json`, matched on `/proc/device-tree/model`), never code.

**Tech Stack:** Rust 1.94.1 (pinned), `serde_json` 1 (`preserve_order`) and `md-5` 0.10 (both already vendored for the updater, copy its pins), std blocking UDP socket, one thread; pytest for wiring, black-box and conformance.

**Spec:** `docs/superpowers/specs/2026-12-07-discovery-daemon-design.md` (approved by the owner 2026-12-07). Wire behaviour: `seestar-spec` `spec/transport/lan-discovery/app-scan.md` (rules R1 to R20a, "Device-side responder", "Reply"), `catalog/discovery/` (`methods/scan_iscope.yaml`, `schemas/ScanIscopeResult.yaml`); session-handshake R3/R4 for the client count.

## Global Constraints

- Clean room with the owner's two recorded exceptions (design §6 and §7): board-string tokens and the `setting2/imager/connect_lock/{is_enable,password}` path names. No other ZWO binary content is read, committed or built; a spec gap goes to the spec's maintainers.
- Dependencies: `serde_json` 1 with `preserve_order` and `md-5` 0.10 only, vendored, built `--release --locked --offline`. No XML crate: the settings lookup is a small hand scanner for one element path.
- Toolchain `1.94.1`, target `armv7-unknown-linux-gnueabihf`, release profile as the fileserver's.
- Port: UDP `0.0.0.0:4720`, no `SO_REUSEADDR`, reply sent from the listening socket to the request's source (R14, R19). Runs as `pi` with no capabilities (port above 1024).
- Sources, all read per request, all readable by `pi` (design §6): `sn` from `sn` in `/home/pi/.ZWO/zwoair_license` (JSON); `ssid` and `serc` from the `ssid=` and `wpa_key_mgmt=` lines of `/home/pi/wlan0.conf` (no other line kept or logged); `bssid` from `/sys/class/net/uap0/address`; `connect_lock`/`password` from `setting2/imager/connect_lock/{is_enable,password}` in `/home/pi/.ZWO/ASIAIR_imager.xml`; `tcp_client_num` from `/proc/net/tcp` and `tcp6`; model rows from `/usr/lib/freestar/models.json` matched on `/proc/device-tree/model` (NUL stripped). Paths are overridable by flags for tests.
- Wire order of `result`: `sn, product_model, can_star_mode_sel_cam, ssid, serc, bssid, is_verified, tcp_client_num, password, connect_lock`; envelope order `jsonrpc, Timestamp, method, result, code, id`; `Timestamp` is seconds since daemon start as `"{secs}.{nanos:09}"`.
- Missing source means the field is omitted; no `sn` means no reply (R8). `password` is sent only when the lock is enabled and a password is stored, `connect_lock: true` only with a password, otherwise both omitted with a log line; `is_verified` is always sent (true iff the licence parses and its `sn` equals the unit's). `password` and every secret are never logged.
- No model constants in code; no `if model ==` logic. Unknown-field rows omit those fields.
- Standing rules: commit and push directly to main; commit trailer exactly `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` and `Claude-Session: https://claude.ai/code/session_01VrJF2bf1Rxr9UmxmVEEKmF`; tests first and watched failing; `cd daemons/discovery && cargo test` and `cargo clippy --all-targets` clean; `cd tools && uv run pytest -q`.

## Review Focus

1. **Hostile datagrams**: empty, 64 KiB, no CR/LF, only CRs, `\r\n` runs, invalid UTF-8, deeply nested JSON, a 1 MB line, NULs. Expected: silence or a spec-defined error, never a panic, never a reply larger than one datagram.
2. **Reply to the wrong place**: a spoofed source on another subnet, source port 0, a broadcast source. Expected: reply goes to exactly the datagram's source; a send error is logged and ignored, the loop continues.
3. **Torn or odd sources**: licence file half-written or not JSON, XML with the element twice, an empty `password`, `wlan0.conf` without `ssid=`, `/proc/net/tcp` lines of unexpected shape, a wrong-length `bssid`. Expected: that field omitted (or `is_verified` false), never a crash, never partial values.
4. **Secret leakage**: the log and the reply must not contain the `wpa_passphrase` line or the lock password in clear, whatever the input. Expected: tests grep captured logs and replies.
5. **Port sharing and restarts**: another process already holds 4720; the daemon is restarted under load. Expected: bind fails and retries (never shares), then `READY=1` only after a successful bind.

---

### Task 1: The crate and the pure protocol layer

**Files:**
- Create: `daemons/discovery/{Cargo.toml,rust-toolchain.toml,.cargo/config.toml,.gitignore}`, `src/lib.rs`, `src/protocol.rs`, `src/main.rs` (placeholder), `vendor/` and `Cargo.lock` (copied from `daemons/updater`, `cargo vendor` offline-pinned to the same versions)
- Copy: `catalog/discovery/` and `spec/transport/lan-discovery/app-scan.md` into `daemons/discovery/spec/` with `LICENSE` and `REVISION` (cite the seestar-spec repo and the commit you copied, as the fileserver's `REVISION` does)
- Test: unit tests inside `src/protocol.rs`

**Interfaces:**
- Consumes: nothing.
- Produces (in `freestar_discovery::protocol`):
  - `pub struct LineReader` with `new()` and `pub fn feed(&mut self, datagram: &[u8]) -> Vec<Vec<u8>>`: appends to one shared buffer, returns each complete line (ending CR or LF, terminator removed) of more than 4 bytes; shorter lines are dropped (R15); the buffer is capped (drop and reset past 64 KiB).
  - `pub enum Outcome { Silent, Reply(Reply) }` and `pub struct Reply { pub id: serde_json::Value, pub kind: ReplyKind }` with `ReplyKind::Scan` or `ReplyKind::Error(i64)` (codes 200 and 100 per R16).
  - `pub fn handle_line(line: &[u8]) -> Vec<Outcome>`: parses one line as a JSON request or batch; exact case-sensitive `scan_iscope` yields `Reply(Scan)`; unknown methods, empty and all-unknown batches are `Silent`; no `id` is error 200; `method` missing or not a string is error 100 (R16).
  - `pub struct Fields { pub sn: Option<String>, pub product_model: Option<String>, pub can_star_mode_sel_cam: Option<bool>, pub ssid: Option<String>, pub serc: Option<String>, pub bssid: Option<String>, pub is_verified: bool, pub tcp_client_num: Option<u32>, pub password: Option<String>, pub connect_lock: Option<bool>, pub custom_model: Option<String> }`
  - `pub fn render(reply: &Reply, fields: &Fields, timestamp: &str) -> Option<Vec<u8>>`: the one-datagram body in the wire orders of Global Constraints, no terminator, LF bytes removed and CR kept (R18); `None` when a `Scan` reply has no `sn`.
  - `pub fn format_timestamp(elapsed: std::time::Duration) -> String`.

- [ ] **Step 1: Scaffold** the crate like `daemons/fileserver` (package `freestar-discovery`, lib `freestar_discovery`, bin `freestar-discovery`, GPL-3.0-or-later), vendor dependencies offline from the updater's vendor directory, copy the spec files and write `REVISION`.
- [ ] **Step 2: Write the failing tests** in `protocol.rs`: `lines_split_on_cr_or_lf` (CR, LF, CRLF each end a line); `short_lines_ignored` (4 bytes or fewer); `reader_state_shared_across_datagrams` (a line split over two feeds is returned once); `no_terminator_no_line` (R1); `several_lines_one_datagram`; `buffer_is_capped`; `scan_iscope_replies` (`{"id":7,"method":"scan_iscope","params":""}` gives `Reply` with id 7); `unknown_method_is_silent`; `method_is_case_sensitive` (`Scan_Iscope` silent); `batch_mixed_replies_only_for_known`; `all_unknown_and_empty_batch_silent`; `missing_id_is_200`; `non_string_method_is_100`; `render_matches_wire_order` (full `Fields` renders the exact byte string for the Global Constraints orders, `Timestamp` `"1.000000002"`); `render_omits_none_fields` (and keeps `is_verified`); `render_without_sn_is_none`; `render_has_no_lf_and_no_terminator`; `format_timestamp_nine_digits` (`1.5s` gives `"1.500000000"`).
- [ ] **Step 3: Run to see them fail:** `cd daemons/discovery && cargo test` fails (items missing).
- [ ] **Step 4: Implement** each item to satisfy its test; no panics on any input (checked arithmetic, bounded recursion by serde_json's own limit).
- [ ] **Step 5: Verify:** `cargo test && cargo clippy --all-targets` pass.
- [ ] **Step 6: Commit:** `feat(discovery): crate and pure protocol layer`.

---

### Task 2: Host sources

**Files:**
- Create: `daemons/discovery/src/host.rs`, `daemons/discovery/src/models.rs`
- Modify: `daemons/discovery/src/lib.rs`
- Test: unit tests inside `host.rs` and `models.rs`

**Interfaces:**
- Consumes: `protocol::Fields` (Task 1).
- Produces:
  - `pub trait Sources { fn read_fields(&self) -> Fields; }` and `pub struct HostSources { pub paths: Paths }` implementing it, where `Paths` holds the overridable file paths named in Global Constraints (defaults are the real ones).
  - Pure helpers, each tested: `pub fn parse_license_sn(bytes: &[u8]) -> Option<String>`; `pub fn parse_hostapd_lines(text: &str) -> (Option<String>, Option<String>)` (ssid, `wpa_key_mgmt` raw text, nothing else retained); `pub fn parse_mac(text: &str) -> Option<String>` (17-char lowercase colon form, else `None`); `pub fn xml_lock(xml: &str) -> LockSetting` with `LockSetting { enabled: Option<bool>, password: Option<String> }` reading `setting2` → `imager` → `connect_lock` → `is_enable` and `password` elements (text content, trimmed; an element appearing twice takes the first); `pub fn lock_fields(l: &LockSetting) -> (Option<bool>, Option<String>)` applying the lock rules of Global Constraints (password returned as lowercase MD5 hex); `pub fn count_clients(tcp: &str, tcp6: &str, local_port: u16, internal: &[std::net::IpAddr]) -> u32` counting distinct remote IPs in ESTABLISHED (`01`) sockets whose local port is `local_port`, treating IPv4-mapped IPv6 as IPv4 and skipping `internal`.
  - In `models.rs`: `pub struct Models` parsed by `Models::parse(json: &str) -> Result<Models, String>` from an ordered list of `{ "match": "<exact board string or token>", "fields": { "product_model": ..., "can_star_mode_sel_cam": ... , "custom_model": ... } }`; `pub fn lookup(&self, board: &str) -> Option<&ModelFields>` where `board` has its NUL stripped and trailing whitespace trimmed; rows are tried in file order; the token rows match a whole `... <TOKEN> Board` token, the S50 row matches the exact default string.
  - `os/profiles` is not used: the table is `os/overlay/usr/lib/freestar/models.json` (created in Task 4).

- [ ] **Step 1: Write the failing tests:** `license_sn_parsed` (valid JSON with `sn`; not JSON, no `sn`, empty `sn` give `None`); `hostapd_lines_keep_only_two` (a file with `wpa_passphrase=` yields only ssid and key mgmt and the function's output never contains the passphrase text); `mac_shapes` (good, uppercase normalised, 16 chars, empty, trailing newline); `xml_lock_reads_elements` (enabled true with password, element absent gives `None`, duplicate takes the first, empty password is `None`); `lock_rules` (absent lock gives `Some(false)` and no password; enabled and password gives `Some(true)` and the MD5 hex; enabled without password gives `(None, None)`); `count_clients_cases` (two sockets from one IP count once, a different port is ignored, a non-ESTABLISHED state is ignored, an internal address is skipped, an IPv4-mapped IPv6 remote counts as its IPv4, garbage lines ignored); `models_lookup_order` (the S50P board string matches S50P not S50; `S30` does not match inside an `S30P` string; the exact default string matches S50; an S50v2 string matches nothing; NUL and newline stripped); `models_bad_json_is_err`; `read_fields_with_fixture_dir` (a temp dir with every file present produces a full `Fields` including `is_verified: true`; removing the licence gives `sn: None` and `is_verified: false`; an unreadable `wlan0.conf` gives `ssid`/`serc` `None` and the rest intact).
- [ ] **Step 2: Run to see them fail.**
- [ ] **Step 3: Implement.** `HostSources::read_fields` reads each file fresh, resolves `localhost` once per call (`ToSocketAddrs`) for the internal set, and logs a one-line reason (file path and kind of failure, never contents) for each omitted field.
- [ ] **Step 4: Verify:** `cargo test && cargo clippy --all-targets`.
- [ ] **Step 5: Commit:** `feat(discovery): host sources and the models table`.

---

### Task 3: The UDP server and `main`

**Files:**
- Create: `daemons/discovery/src/server.rs`, `daemons/discovery/tests/server.rs`, `daemons/discovery/tests/fuzz.rs`
- Modify: `daemons/discovery/src/main.rs`, `src/lib.rs`

**Interfaces:**
- Consumes: Tasks 1 and 2.
- Produces: `pub fn bind(addr: SocketAddr) -> io::Result<UdpSocket>` (plain `UdpSocket::bind`, no reuse option); `pub fn serve(sock: UdpSocket, sources: Arc<dyn Sources + Send + Sync>, start: Instant, stop: Arc<AtomicBool>)` (loop: `recv_from` with a 250 ms read timeout so `stop` is honoured; feeds the shared `LineReader`; for each reply outcome reads fields once and sends one datagram to that datagram's source); binary `freestar-discovery --listen ADDR` (default `0.0.0.0:4720`) and flags for each path in Task 2, bind retry 40 x 500 ms then `notify_ready()` (`READY=1`), as the fileserver's `main.rs`.

- [ ] **Step 1: Write the failing loopback tests** in `tests/server.rs` with a fake `Sources`: `answers_a_scan` (reply parses, `result.sn` present, source port is the listening port); `no_reply_without_terminator`; `no_reply_for_unknown_method`; `two_lines_two_replies`; `reply_goes_to_the_latest_sender` (a line split across two sockets replies to the second); `no_sn_no_reply`; `reply_is_one_datagram_without_lf`; `survives_send_error` (a source address that cannot be answered does not stop the loop); `bind_fails_when_port_is_held` (a second `bind` on the same port is `Err`); `fields_are_read_per_request` (the fake changes between two scans and the second reply shows the change); `logs_contain_no_secrets` (capture the logger sink with a fake source holding a known password and passphrase-like string; neither appears).
- [ ] **Step 2: Write `tests/fuzz.rs`:** a seeded generator (as the fileserver's fuzz test) sends 5,000 random datagrams (random bytes, valid JSON with random fields, truncations of a valid request, nested arrays, huge lines) and asserts the server is still answering a valid scan afterwards and every reply is at most 65,507 bytes.
- [ ] **Step 3: Run to see them fail:** `cargo test` (server missing).
- [ ] **Step 4: Implement** `server.rs` and `main.rs`; a log line per omitted field (from Task 2) goes to stderr/journal.
- [ ] **Step 5: Verify:** `cargo test && cargo clippy --all-targets`.
- [ ] **Step 6: Commit:** `feat(discovery): the UDP responder and main`.

---

### Task 4: The unit, the image, the models table and the wiring and conformance tests

**Files:**
- Create: `os/overlay/etc/systemd/system/freestar-discovery.service`, `os/overlay/usr/lib/freestar/models.json`, `daemons/discovery/README.md`, `tools/tests/test_discovery_daemon_wiring.py`, `tools/tests/test_discovery_blackbox.py`, `tools/tests/test_discovery_conformance.py`
- Modify: `os/build.sh`, `daemons/README.md`, `os/README.md`

**Interfaces:**
- Consumes: Tasks 1 to 3.
- Produces: `/usr/lib/freestar/freestar-discovery` (0755) and the enabled unit in the image; `models.json` with four rows in this order: S50P (`ZWO SeeStar S50P Board`-style token, `Seestar S50P`, `can_star_mode_sel_cam` true), S30P (`Seestar S30P`, true), S30 (`Seestar S30`, false), S50 default (exact `ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)`, `Seestar S50`, false). Use the exact token form recorded in the `seestar_alp` emulator README (`...S50P Board` etc.); no S50 v2 row.

- [ ] **Step 1: Write the failing pytest tests.**
  - `test_discovery_daemon_wiring.py` (mirror the fileserver's): unit has `Before=freestar-stock-world.service`, `After=` `home-pi.mount local-fs.target`, `Type=notify`, `NotifyAccess=main`, `User=pi`, `NoNewPrivileges=yes`, `ProtectSystem=full`, no `AmbientCapabilities`, `Restart=always`, `StartLimitIntervalSec=0`, no `PrivateTmp`/`ExecStartPre` (comment lines stripped); `build.sh` builds, installs 0755 and enables it; `models.json` parses, has these four `match` rows in order with the product models and flags above and no `S50v2`.
  - `test_discovery_blackbox.py`: builds the binary, runs it on a free loopback UDP port with a fixture directory of sources, sends a scan, and checks the reply fields against the fixture, field order, and that a datagram without a terminator gets nothing.
  - `test_discovery_conformance.py` (like `test_updater_conformance.py`): validates the daemon's reply `result` against `daemons/discovery/spec/catalog/discovery/schemas/ScanIscopeResult.yaml`.
- [ ] **Step 2: Run to see them fail.**
- [ ] **Step 3: Implement.** The unit follows `freestar-fileserver.service` (comments in the same style, no capability lines, `ExecStart=/usr/lib/freestar/freestar-discovery`); `os/build.sh` gets the discovery cross-build, install and enable lines beside the fileserver's; `models.json` as above; READMEs: a status row in `daemons/README.md` and a note in `os/README.md` that the daemon runs only under a Freestar boot and the stock imager's responder takes over on stock.
- [ ] **Step 4: Run** `cd tools && uv run pytest -q tests/test_discovery_daemon_wiring.py tests/test_discovery_blackbox.py tests/test_discovery_conformance.py`, then the whole `uv run pytest -q` and `cargo test`.
- [ ] **Step 5: Build the image on a clean tree** (`os/build.sh out/p2 out/os-d` after committing) and inspect it: `/usr/lib/freestar/freestar-discovery` is an ARM EABI5 executable, mode 0755, `models.json` present, unit linked into `multi-user.target.wants`; run `os/check-reproducible.sh` as the fileserver task did.
- [ ] **Step 6: Commit:** `feat(os): build and start freestar-discovery before the stock world`.

---

### Task 5: The on-unit test plan (document only)

**Files:**
- Create: `docs/superpowers/plans/2026-12-07-discovery-daemon-on-unit.md`

**Interfaces:**
- Consumes: the built image from Task 4; `freestar-upload` and the updater already on the unit.
- Produces: a test plan for the owner and Claude to run together (nothing here touches the scope).

- [ ] **Step 1: Write the plan** in the style of the fileserver's on-unit plan, with these tests and expected results (names and booleans only in notes, never values): take a stock reference scan first (stock boot, nothing of ours running); install the image with `enabled` set and boot Freestar; confirm UDP 4720 has exactly one owner (ours) and the imager stays up; scan and compare every field against the reference (present/absent and shape, plus equality checks computed on the scope and reported as match booleans); the first check is that `pi` can read every source (the daemon's log has no omitted-field lines); stop the stock world and confirm scanning still works; take `tcp_client_num` readings with 0, 1 and 2 connections to 4700; a hostile-datagram pass from the Mac (no terminator, junk, unknown method) gets silence and the daemon stays up; the owner opens the phone app and confirms the scope is listed (and what the app does with `password` absent); then, on a stock boot with the owner, enable the connection lock in the app and record which of the two XML elements appear (settles design §7's lock-without-password case) and disable it again; finish by rebooting to stock and confirming p3 `9752a118…`.
- [ ] **Step 2: Commit:** `docs(plan): on-unit test plan for the discovery daemon`.
