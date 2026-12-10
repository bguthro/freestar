# Freestar front for port 4700 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Rust daemon, `freestar-front`, that takes outside traffic for TCP 4700, runs the signed handshake and `rpc1` encryption with each client, and relays plain JSON to the stock imager on `127.0.0.1:4700`.

**Architecture:** A new library crate `daemons/seestar-crypto` holds all wire crypto (signature check, challenge, key-envelope wrap, key schedule, `rpc1` records); the guider bridge moves onto it. `daemons/front` holds a pure per-client session state machine (no sockets) and a thin network layer (listener, one loopback upstream per client, cap, idle close). A systemd unit adds an iptables-legacy `REDIRECT` from outside 4700 to 4705 only while the daemon runs.

**Tech Stack:** Rust 1.94.1 (pinned), RustCrypto `rsa` 0.9 (`sha1`, `sha2`, OAEP), `hkdf` 0.12, `sha2` 0.10, `aes-gcm` 0.10, `base64` 0.22, `serde_json`; Python 3 + pytest for wiring and interop tests; iptables-legacy on the unit.

**Spec:** `docs/superpowers/specs/2026-12-10-front-daemon-design.md` (approved 2026-12-10). Wire rules: seestar-spec `spec/control/secure-communication.md` R9 to R16 and R29 to R41; interop reference `~/dev/seestar_alp/device/rpc_crypto.py` (read-only, never copied into the repo).

## Global Constraints

- Daemon listen port **4705**; upstream **`127.0.0.1:4700`**; hard cap **2** clients; unverified idle close after **15 s**.
- Config `/home/pi/freestar/front.json` with members `listen_port`, `upstream`, `public_key` (absolute PEM path), `max_clients`; same validation style as `daemons/guider/src/config.rs` (bad values warn once and fall back to the defaults above).
- Key envelope: 48 random bytes; RSA-OAEP, MGF1 and hash SHA-256, label `b"seestar-rpc-envelope-v1:" + challenge`; reply object members in this order: `version` 1, `wrap` `"RSA-OAEP-SHA256"`, `kdf` `"HKDF-SHA256"`, `cipher` `"AES-128-GCM"`, `msg_fmt` `"rpc1"`, `data` (base64 of the ciphertext).
- Key schedule per direction: HKDF-SHA256, salt `secret[0..16]`, IKM `secret[16..48]`, info `b"seestar-rpc-v1/json/c2s"` or `b"seestar-rpc-v1/json/s2c"`, 20 bytes out: AES-128 key `[0..16]`, nonce prefix `[16..20]`.
- Record: line `rpc1:` + base64(header ‖ ciphertext ‖ 16-byte tag); header (36 bytes) = session id `secret[0..16]` ‖ counter u64 big-endian ‖ nonce (nonce = prefix ‖ counter). AAD = `b"seestar-field-v1"` ‖ direction byte (`0x00` client-to-device, `0x01` device-to-client) ‖ header ‖ `b"\x00\x04json\x00\x00\x00\x00\x00\x00"`. Send counter starts at 1; a received counter must be strictly greater than the last accepted (first accepted is 1). Plaintext 1 to 2,097,152 bytes; decoded record 52 to 2,097,204 bytes; canonical base64; decrypted text has no NUL.
- Plaintext methods on an armed connection (spec R34): `get_verify_str`, `verify_client`, `pi_set_ap`, `pi_get_ap`, `pi_station_set`, `test_connection`.
- Challenge: base64 of 24 random bytes (32 characters). Signature: SHA1withRSA PKCS#1 v1.5 over the challenge bytes, base64.
- Never log request or reply bodies; log method names, ids, sizes, outcomes. No key, secret or session value in the repo or logs. The compatibility private key is never committed.
- Crates fetch from crates.io with `Cargo.lock` and `--locked`; `.cargo/config.toml` like the guider's; release profile `opt-level = "s"`, `lto`, `codegen-units = 1`, `panic = "abort"`, `strip`; `license = "GPL-3.0-or-later"`.
- Never test with the Seestar app.

## Review Focus

1. A client that sends a second `get_verify_str` mid-session: the old session must be dropped and the next records under the old keys must close the connection (spec R10).
2. A slow or stalled upstream (stock imager busy, e.g. during `iscope_start_view`): the client side must keep accepting heartbeats; nothing may block the listener or other clients.
3. Partial lines and very long lines (over 2 MB) from either side: no unbounded buffering; over-size closes the connection.
4. The redirect rule after a daemon crash or `systemctl kill`: it must be gone (`ExecStopPost` runs on failure too).
5. Interleaving: replies to plaintext requests going back plain while encrypted replies and events flow on the same connection (spec R39).

---

### Task 1: The `seestar-crypto` crate

**Files:**
- Create: `daemons/seestar-crypto/{Cargo.toml,rust-toolchain.toml,.cargo/config.toml,src/lib.rs,src/tests.rs}`
- Create: `daemons/seestar-crypto/src/testdata/` (copy the guider's throwaway `signed-test-key.pem` and `signed-test-key.pub.pem`)
- Create: `tools/research/rpc1_vectors.py` (prints known-answer vectors; imports seestar_alp's `rpc_crypto.py` from a path given on the command line; not run in CI)

**Interfaces:**
- Produces:
  - `pub fn parse_public_key(pem: &str) -> Option<RsaPublicKey>` (SPKI or PKCS#1)
  - `pub fn new_challenge() -> Option<String>`
  - `pub fn signature_ok(key: &RsaPublicKey, data: &str, sign_b64: &str) -> bool`
  - `pub struct Envelope { pub secret: [u8; 48], pub json: serde_json::Value }` and `pub fn wrap_envelope(key: &RsaPublicKey, challenge: &str) -> Option<Envelope>` (random secret) plus `pub fn wrap_envelope_with(key, challenge, secret: [u8; 48]) -> Option<Envelope>` for tests
  - `pub enum Role { Device, Client }`; `pub struct Session` with `pub fn new(secret: &[u8; 48], role: Role) -> Session`, `pub fn seal(&mut self, plaintext: &str) -> Result<String, RecordError>` (returns the `rpc1:` line without CRLF), `pub fn open(&mut self, line: &str) -> Result<String, RecordError>`
  - `pub enum RecordError { NotRecord, BadBase64, Size, WrongSession, BadNonce, Replay, Tag, Nul, Utf8 }`
  - `pub const PLAINTEXT_METHODS: [&str; 6]`

- [ ] **Step 1: Generate the known-answer vectors.** Write `tools/research/rpc1_vectors.py`: with secret = bytes 0..47 (`bytes(range(48))`), print the client-role `encrypt('{"id":1,"method":"get_device_state"}')` line at counter 1 and at counter 2, and the device-to-client line for `{"id":1,"result":0}` at counter 1 (build it by swapping the session's send and receive keys). Run: `python3 tools/research/rpc1_vectors.py ~/dev/seestar_alp/device` (needs `cryptography`). Expected: three `rpc1:` lines. Paste them into the tests as constants with a comment naming the script.
- [ ] **Step 2: Write the failing tests** in `src/tests.rs`:
  - `client_seal_matches_reference_vector`: `Session::new(&SECRET, Role::Client).seal(MSG)` equals vector 1, then vector 2.
  - `device_opens_reference_vector`: `Session::new(&SECRET, Role::Device).open(V1) == MSG`.
  - `device_seal_matches_reference_vector`: device seal of `{"id":1,"result":0}` equals vector 3.
  - `replay_is_rejected`: opening V1 twice gives `Err(Replay)` the second time; opening V2 then V1 gives `Err(Replay)`.
  - `tamper_is_rejected`: flip one ciphertext byte → `Err(Tag)`; wrong session id → `Err(WrongSession)`; nonce prefix not matching → `Err(BadNonce)`; `rpc1:` + non-canonical base64 → `Err(BadBase64)`; decoded length 51 → `Err(Size)`; plaintext containing `\0` → `Err(Nul)`.
  - `envelope_round_trips_with_label`: using the test keypair, `wrap_envelope_with(pub, CH, SECRET)` decrypts with the private key and label `seestar-rpc-envelope-v1:`+CH to `SECRET`, fails with any other label; `json` members are exactly `version, wrap, kdf, cipher, msg_fmt, data` in that order with the Global Constraints values.
  - `signature_check`: a SHA1withRSA signature made with the test private key over a challenge verifies; a different challenge does not; garbage base64 does not.
  - `challenge_is_32_chars_of_base64`.
- [ ] **Step 3: Run** `cd daemons/seestar-crypto && cargo test`. Expected: compile errors (functions missing).
- [ ] **Step 4: Implement** in `src/lib.rs` with the Global Constraints values. `Session` keeps send counter (starts 0, increments before use) and last accepted receive counter (0). Role `Device` seals with the s2c keys and direction byte `0x01`, opens with c2s and `0x00`; `Client` the reverse. Signature code moves from `daemons/guider/src/bridge.rs` (`parse_public_key`, `new_challenge`, the body of `signature_ok`) with the same behaviour.
- [ ] **Step 5: Run** `cargo test` and `cargo clippy -- -D warnings`. Expected: all pass, no warnings.
- [ ] **Step 6: Commit** `feat(seestar-crypto): wire crypto for the signed handshake and rpc1 records`.

### Task 2: Guider bridge on the shared crate

**Files:**
- Modify: `daemons/guider/Cargo.toml` (add `seestar-crypto = { path = "../seestar-crypto" }`; drop direct `sha1`/`base64` if no longer used)
- Modify: `daemons/guider/src/bridge.rs`, `daemons/guider/src/main.rs`

**Interfaces:**
- Consumes: `seestar_crypto::{parse_public_key, new_challenge, signature_ok}`.
- Produces: `freestar_guider::bridge::parse_public_key` stays exported as a re-export so `main.rs` and tests are unchanged in shape.

- [ ] **Step 1: Run the guider's tests first** `cd daemons/guider && cargo test 2>&1 | tail -3` and record the pass count. Expected: all pass.
- [ ] **Step 2: Replace** the three functions in `bridge.rs` with calls into `seestar_crypto`; keep the bridge's behaviour (9.31-style `0` reply, no envelope: the guider ports are outside the `rpc1` gate).
- [ ] **Step 3: Run** `cargo test` (same count, all pass), `cargo clippy -- -D warnings`, and `cd ../../tools && uv run pytest -q tests/test_guider_daemon_wiring.py`. Expected: pass.
- [ ] **Step 4: Commit** `refactor(guider): signed admission uses seestar-crypto`.

### Task 3: Front crate skeleton and config

**Files:**
- Create: `daemons/front/{Cargo.toml,rust-toolchain.toml,.cargo/config.toml,src/lib.rs,src/main.rs,src/config.rs,src/config_tests.rs}`

**Interfaces:**
- Produces: `pub struct Config { pub listen_port: u16, pub upstream: SocketAddr, pub public_key: Option<String>, pub max_clients: usize }`, `impl Default` (4705, 127.0.0.1:4700, None, 2), `pub fn read(path: &Path) -> Config`.

- [ ] **Step 1: Write failing tests** `config_tests.rs`: missing file → defaults; full valid file → values; `listen_port` 0 or not a number → default with a warning; `upstream` not `ip:port` → default; `public_key` relative → `None`; `max_clients` 0 or over 8 → 2.
- [ ] **Step 2: Run** `cargo test`. Expected: fail.
- [ ] **Step 3: Implement** following `daemons/guider/src/config.rs` (warn once, fall back). `main.rs`: parse `--config <path>` (default `/home/pi/freestar/front.json`), read the key (`seestar_crypto::parse_public_key`); with no usable key, log it and exit non-zero (fail closed: the service restarts and the redirect is not added, so 4700 stays direct).
- [ ] **Step 4: Run** `cargo test`, `cargo clippy -- -D warnings`. Expected: pass.
- [ ] **Step 5: Commit** `feat(front): crate and config`.

### Task 4: The per-client session state machine

**Files:**
- Create: `daemons/front/src/session.rs`, `daemons/front/src/session_tests.rs`

**Interfaces:**
- Consumes: Task 1's `Session`, `Role::Device`, `wrap_envelope`, `signature_ok`, `new_challenge`, `PLAINTEXT_METHODS`.
- Produces:
  - `pub enum Out { ToClient(String), ToUpstream(String), Close(&'static str) }` (lines without CRLF; the network layer adds `\r\n`)
  - `pub struct ClientSession` with `pub fn new(key: Arc<RsaPublicKey>) -> Self`, `pub fn from_client(&mut self, line: &str) -> Vec<Out>`, `pub fn from_upstream(&mut self, line: &str) -> Vec<Out>`, `pub fn verified(&self) -> bool`, and a test-only constructor that injects the challenge and secret.

- [ ] **Step 1: Write failing tests** (`session_tests.rs`, test keypair, seestar-crypto `Role::Client` as the simulated client):
  - `unverified_only_test_connection_is_forwarded`: `test_connection` → `ToUpstream`; `get_device_state` → nothing.
  - `get_verify_str_is_answered_locally`: reply `{"id":N,"code":0,"result":{"str":<32 chars>}, ...}` as `ToClient`, nothing upstream.
  - `verify_client_good_signature_returns_envelope`: reply carries `result.key_envelope` with the six members; client unwraps it with the private key and the challenge label.
  - `verify_client_bad_signature_is_207`; `verify_client_without_challenge_is_207`; `verify_client_bad_params_is_105`.
  - `armed_record_is_decrypted_and_forwarded`: client seals `{"id":7,"method":"get_device_state"}` → `ToUpstream` with that exact text.
  - `armed_plain_allowlisted_is_forwarded_and_its_reply_goes_back_plain`: plain `test_connection` id 9 forwarded; upstream reply with id 9 → `ToClient` plain.
  - `armed_plain_other_closes`: plain `pi_get_time` → `Close`.
  - `armed_bad_record_closes` and `armed_replay_closes`.
  - `upstream_reply_and_events_are_sealed`: upstream `{"id":7,...}` and `{"Event":"PiStatus",...}` → `ToClient` lines starting `rpc1:` that the client opens to the same text.
  - `upstream_line_with_allowlisted_method_goes_plain` (spec R39 classifier).
  - `new_get_verify_str_drops_the_session`: after arming, `get_verify_str` resets; an old-key record then closes.
  - `batch_record_is_forwarded_as_one_line`: a sealed `[{...},{...}]` → one `ToUpstream`.
  - `verify_methods_are_never_forwarded`.
- [ ] **Step 2: Run** `cargo test session`. Expected: fail.
- [ ] **Step 3: Implement** the state machine: states Unverified (issued challenge optional) and Armed(Session). Parse inbound plaintext with `serde_json` only to read `method`/`id` (objects and arrays: every element's `method` must be allowlisted for a plain line). Keep a small set of plaintext request ids awaiting a plain reply (bounded; drop the oldest past 64). Error replies use the stock shape `{"jsonrpc":"2.0","Timestamp":...,"method":<m>,"code":<c>,"error":<text>,"id":<id>}` matching the guider bridge's error replies.
- [ ] **Step 4: Run** `cargo test`, `cargo clippy -- -D warnings`. Expected: pass.
- [ ] **Step 5: Commit** `feat(front): per-client handshake and rpc1 state machine`.

### Task 5: Network layer, cap, idle close, readiness

**Files:**
- Create: `daemons/front/src/net.rs`, `daemons/front/tests/blackbox.rs`
- Modify: `daemons/front/src/main.rs`, `daemons/front/Cargo.toml` (`freestar-sdnotify = { path = "../sdnotify" }`)

**Interfaces:**
- Consumes: `ClientSession`, `Out`, `Config`.
- Produces: `pub fn serve(listener: TcpListener, cfg: Config, key: Arc<RsaPublicKey>) -> std::io::Result<()>`; `main.rs` binds `0.0.0.0:<listen_port>` (retry the bind for up to 20 s like the image filer), then calls `freestar_sdnotify::ready();`, then `serve`.

- [ ] **Step 1: Write failing blackbox tests** (`tests/blackbox.rs`): a fake upstream (a TCP listener in the test that echoes requests as `{"id":<id>,"code":0,"result":"echo:<method>"}` and can push an event line), the front on an ephemeral port, a client using `seestar_crypto::Session` in `Role::Client`:
  - `handshake_then_encrypted_round_trip`.
  - `events_from_upstream_reach_the_client_sealed`.
  - `third_client_gets_the_alert_and_is_closed`: text `"Exceed the maximum number of connections"`.
  - `unverified_client_is_closed_after_idle` (make the 15 s a `Config`-free constant overridable in tests via a hidden `--idle-ms` flag or a `serve_with` test hook).
  - `upstream_close_closes_the_client` and `client_close_closes_the_upstream`.
  - `long_line_over_limit_closes` (2,097,205 + base64 overhead bytes without a newline).
  - `slow_upstream_does_not_block_other_clients`.
- [ ] **Step 2: Run** `cargo test --test blackbox`. Expected: fail.
- [ ] **Step 3: Implement** with std threads: one accept loop; per client a reader thread for each side and a writer guarded by a mutex (seal and write under one lock so counters go out in order). Line reading bounded at the Global Constraints size; the upstream connect happens on accept (if it fails, close the client).
- [ ] **Step 4: Run** `cargo test`, `cargo clippy -- -D warnings`. Expected: pass.
- [ ] **Step 5: Commit** `feat(front): relay, client cap and idle close`.

### Task 6: Interop with seestar_alp's client code

**Files:**
- Create: `tools/tests/test_front_interop.py`

- [ ] **Step 1: Write the test**: build `daemons/front` (`cargo build --quiet`), start a fake upstream in Python (same echo behaviour as Task 5), write a temporary `front.json` pointing `public_key` at `daemons/seestar-crypto/src/testdata/signed-test-key.pub.pem`, start the binary on an ephemeral port, then import `rpc_crypto` from `~/dev/seestar_alp/device` (skip the test if that path or `cryptography` is missing), sign the challenge with the throwaway private key (`cryptography`), unwrap the envelope with `RpcSession.from_envelope`, and assert: an encrypted `get_device_state` round trip decrypts to the echo; a pushed event arrives as `rpc1:` and decrypts; a plain `test_connection` gets a plain reply. Kill the daemon by exact pid in a `finally`.
- [ ] **Step 2: Run** `cd tools && uv run pytest -q tests/test_front_interop.py`. Expected: PASS (or SKIP on a machine without seestar_alp).
- [ ] **Step 3: Commit** `test(front): interop with seestar_alp's rpc1 client`.

### Task 7: Service, redirect and image wiring

**Files:**
- Create: `os/overlay/etc/systemd/system/freestar-front.service`, `os/overlay/usr/lib/freestar/front-redirect.sh`, `daemons/front/README.md`, `tools/tests/test_front_daemon_wiring.py`
- Modify: `os/build.sh` (build and install `freestar-front`, enable the unit), `daemons/README.md`

**Interfaces:**
- `front-redirect.sh add|del`: `add` runs `iptables-legacy -t nat -C PREROUTING ! -i lo -p tcp --dport 4700 -j REDIRECT --to-ports 4705 || iptables-legacy -t nat -A ...`; `del` loops `iptables-legacy -t nat -D ...` until it fails (removes duplicates); both exit 0.

- [ ] **Step 1: Write failing wiring tests** (`test_front_daemon_wiring.py`, same style as `test_guider_daemon_wiring.py`): crate locked and GPL with `panic = "abort"`; `freestar_sdnotify::ready();` called after the bind in `main.rs`; the unit has `Type=notify`, `User=pi`, `Restart=always`, `ExecStartPost=+/usr/lib/freestar/front-redirect.sh add`, `ExecStopPost=+/usr/lib/freestar/front-redirect.sh del`, `After=freestar-stock-world.service`; `front-redirect.sh` uses `iptables-legacy`, `! -i lo`, port 4705; `build.sh` builds `daemons/front` with `--locked` and installs `/usr/lib/freestar/freestar-front`, and enables `freestar-front.service`; no `.pem` other than the throwaway test keys and no `front.json` committed; no source line logs a request body (grep `main.rs`, `net.rs`, `session.rs` for log calls that format the line variable).
- [ ] **Step 2: Run** `cd tools && uv run pytest -q tests/test_front_daemon_wiring.py`. Expected: fail.
- [ ] **Step 3: Implement** the unit (model `freestar-image-filer.service`; comments say why the redirect lives in the hooks), the script, the build lines (mirroring the guider's), README (what it does, config members, rollback: `systemctl stop freestar-front`; direct outside access to 4705 is left open on purpose, since it behaves exactly like 4700 through the redirect: design open item 1).
- [ ] **Step 4: Run** the wiring test and the whole Python suite `cd tools && uv run pytest -q 2>&1 | tail -3`. Expected: pass (the known Mac-only fuzz flake may appear; note it if so).
- [ ] **Step 5: Build the image** `os/build.sh <kernel-out> <out>` as the earlier releases were built. Expected: success, `freestar-front` in the image.
- [ ] **Step 6: Commit** `feat(front): service, redirect hooks and image wiring`.

### Task 8: On the unit (owner present)

**Files:**
- Create: `docs/validation/front-on-unit.md`
- Modify: `docs/research/deferred.md` (anything newly put off), `docs/research/imager-roadmap.md` (stage 0 status)

- [ ] **Step 1: Ask the owner for the session.** Scope indoors and parked, no motion. Install the release with `freestar-upload` as before; put `/home/pi/freestar/front.json` with `public_key` pointing at the same public key file the guider uses. Before installing, confirm the image holds `/usr/lib/freestar/freestar-front` and `multi-user.target.wants/freestar-front.service`. The unit starts only once `front.json` exists: `sudo systemctl start freestar-front` after writing it.
- [ ] **Step 2: Confirm the assumption first:** from the unit, a loopback client to `127.0.0.1:4700` sees `PiStatus` events within a few minutes (design "left to the builder" item 0). Expected: yes; if not, stop and report.
- [ ] **Step 3: Run with seestar_alp's client code** from the Mac against `192.168.11.124:4700`: handshake, encrypted `get_device_state`, events arrive sealed, scenery `iscope_start_view` and `iscope_stop_view` return 0, `test_connection` heartbeats for 5 minutes with no drop, a third client gets the Alert, `journalctl -u freestar-front` shows no message bodies. Expected: all hold.
- [ ] **Step 4: Rollback check:** `sudo systemctl stop freestar-front`; `iptables-legacy -t nat -S` shows no 4700 rule; a direct client (handshake with the compatibility key) works against the stock imager; start the front again and the rule returns. Then `sudo systemctl kill -s KILL freestar-front`: once systemd has restarted it, `iptables-legacy -t nat -S PREROUTING` shows exactly one 4700 rule. Also leave a verified client silent for 20 s and confirm the front closes it.
- [ ] **Step 5: Write** `docs/validation/front-on-unit.md` (results, OBSERVED/READ marks), update the roadmap row and the deferred list, commit `docs(front): on-unit validation`.
