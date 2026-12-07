# freestar-fileserver Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build `freestar-fileserver`, the open replacement for ZWO's `zwoair_file_server` (HTTP on TCP 80), host-tested, cross-built into the image, enabled and started before the stock world.

**Architecture:** A Rust crate `daemons/fileserver/` laid out like `daemons/updater/` (pure `protocol.rs`, I/O in `server.rs`, `main.rs`, loopback `tests/`, vendored CC0 `spec/`). `httparse` (vendored) parses request heads; everything the spec pins (routes, ETag, Range, limiter, uploads) is our std code. It runs as `pi` with only `CAP_NET_BIND_SERVICE`.

**Tech Stack:** Rust 1.94.1 (pinned), `httparse` 1.10.1 (the only dependency), std blocking sockets, thread per connection with a cap of 16; pytest for wiring and a black-box check.

**Spec:** `docs/superpowers/specs/2026-12-07-fileserver-daemon-design.md` (approved by the owner 2026-12-07). Behaviour comes from `seestar-spec` `spec/media/files-and-album.md` ("HTTP 80", R18 to R19d; "HTTP download limiting", R15; the 9.75 `/ai_process` notes), never from a ZWO binary. Read the design doc first; section numbers below (§5.x) are its.

## Global Constraints

- Clean room: no ZWO binary, script or decompilation is read, committed or built; a spec gap goes back to the spec's maintainers (design §9), not filled from a binary.
- Dependencies: `httparse` 1.10.1 only, vendored (`cargo vendor`), built `--release --locked --offline`.
- Toolchain `1.94.1`, target `armv7-unknown-linux-gnueabihf`, release profile as the updater's (`opt-level "s"`, `lto`, `codegen-units 1`, `panic "abort"`, `strip`).
- Defaults: listen `0.0.0.0:80`; image root `/boot/Image`; tmp root `/run/freestar/stock-tmp`; upload dir `<tmp>/zwo/Image`; rate file `<tmp>/zwo/http_download_rate_limit`.
- Limits (design §5): 5 requests per connection; 5 s keep-alive, read and write timeouts; 16 concurrent connections; request head 8192 bytes, 32 headers (`431`); chunk size 32768; upload 64 MiB per file, 128 MiB per directory (`413`); rate-limit file range 65536 to 67108864, default 1048576, re-read at most every 20 s, bucket capacity rate/20.
- Exact texts: `403` body `Access forbidden`; `404` body `File not found`; missing multipart field `400` body `No file uploaded`; all `text/plain`. Downloads: `Content-Type: application/octet-stream`, `Accept-Ranges: bytes`, `ETag` = resolved path, size, mtime seconds, concatenated, unquoted.
- The download routes never write; uploads write only under the upload dir, to a hidden temporary name renamed on a complete body.
- Standing rules: commit and push directly to main; commit trailer exactly `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` and `Claude-Session: https://claude.ai/code/session_01VrJF2bf1Rxr9UmxmVEEKmF`; no home paths or serial numbers in committed files; no ZWO binary anywhere; the Seestar app is never a test step; nothing runs on the scope in this plan (Task 5 writes the on-unit plan only).
- Tests first and watched failing; run `cd daemons/fileserver && cargo test` and `cd tools && uv run pytest -q`; `cargo clippy --all-targets` must be clean.

## Review Focus

Failure modes the spec implies but no obvious task test covers; each has its test in the named task.

1. **Traversal by encoding**: `%2e%2e`, `%252e`, `..%2f`, a backslash, NUL, a double slash, an absolute-looking path, a path whose canonical form leaves the root. Expected: `403` or `404`, never a file outside the root (Task 1 `resolve` tests; Task 2 integration).
2. **Slow or hostile clients**: a client that sends the head one byte at a time, never finishes it, or never reads the body. Expected: dropped at the 5 s timeout, slot freed, other clients unaffected (Task 2).
3. **Number overflow in Range and Content-Length**: `bytes=0-99999999999999999999`, `bytes=-0`, `bytes=5-2`, a `Content-Length` larger than u64. Expected: the full file, `416`, or `400`, never a panic or a wrong slice (Task 1, Task 3).
4. **Request smuggling and framing on uploads**: both `Content-Length` and `Transfer-Encoding`, a duplicate `Content-Length`, a body shorter than declared, `Expect: 100-continue`. Expected: a clear refusal, nothing partially stored (Task 3).
5. **RAM exhaustion through uploads**: many concurrent uploads, the same name raced, a lying length. Expected: caps enforced on bytes actually received, the directory total never exceeded, leftover temporary files removed at start (Task 3).

---

### Task 1: The crate and the pure protocol layer

**Files:**
- Create: `daemons/fileserver/Cargo.toml`, `rust-toolchain.toml`, `.cargo/config.toml`, `.gitignore`, `src/lib.rs`, `src/protocol.rs`, `src/main.rs` (placeholder `fn main() {}`), `vendor/` (from `cargo vendor`), `Cargo.lock`
- Copy: the CC0 catalog needed for reference into `daemons/fileserver/spec/` with `LICENSE` and `REVISION` (the `files` and `common` catalog dirs, as the updater did; `REVISION` cites zmerlynn/seestar-spec commit `cb1c987`, the same as `daemons/updater/spec/REVISION`)
- Test: unit tests inside `src/protocol.rs`

**Interfaces:**
- Consumes: nothing.
- Produces (all in `freestar_fileserver::protocol`):
  - `pub const MAX_HEAD: usize = 8192; MAX_HEADERS: usize = 32; CHUNK: usize = 32768; MAX_UPLOAD_FILE: u64 = 64 << 20; MAX_UPLOAD_DIR: u64 = 128 << 20; DEFAULT_RATE: u64 = 1_048_576`
  - `pub fn resolve(base: &Path, url_path: &str) -> Result<PathBuf, Forbidden>`: percent-decode once; `Forbidden` for NUL, a `..` segment, a backslash, an invalid UTF-8 escape; otherwise `base` joined with the segments (empty and `.` segments skipped). Purely lexical, no filesystem access.
  - `pub fn contained(base: &Path, p: &Path) -> bool`: both canonicalised, `p` starts with `base`.
  - `pub fn etag(path: &Path, size: u64, mtime_secs: u64) -> String`: `format!("{}{}{}", path.display(), size, mtime_secs)`.
  - `pub enum RangeSpec { Full, Partial { start: u64, end: u64 /* inclusive */ }, Unsatisfiable }`
  - `pub fn parse_range(range: Option<&str>, if_range: Option<&str>, current_etag: &str, size: u64) -> RangeSpec`
  - `pub fn parse_rate_limit(contents: std::io::Result<Vec<u8>>) -> Option<u64>`: `None` is "no limiting".
  - `pub struct Bucket` with `Bucket::new(rate: u64, now: Instant) -> Bucket` and `fn wait_for(&mut self, bytes: usize, now: Instant) -> Duration` (how long to sleep before sending `bytes`; capacity `rate/20`, never below one chunk's worth of progress).
  - `pub fn multipart_boundary(content_type: &str) -> Option<String>` and `pub fn read_file_part<R: Read, W: Write>(r: R, boundary: &str, limit: u64, out: W) -> Result<FilePart, MultipartError>` where `FilePart { filename: String, len: u64 }` and `MultipartError` has `NoFile`, `Malformed`, `TooLarge`, `Io`. Streams the first part named `file`; never buffers the body.

- [ ] **Step 1: Scaffold.** Create the crate files modelled on `daemons/updater` (package `freestar-fileserver`, lib `freestar_fileserver`, bin `freestar-fileserver`, GPL-3.0-or-later, the same release profile); `[dependencies] httparse = "1.10.1"`; run `cargo vendor vendor` once with network, commit `vendor/` and `Cargo.lock`; `.cargo/config.toml` as the updater's (vendored-sources, armv7 linker). `cargo build` succeeds offline.
- [ ] **Step 2: Write the failing tests** in `protocol.rs`:
  - `resolve_joins_plain_paths`: `resolve(b, "/MyWorks/a%20b.jpg") == b/MyWorks/a b.jpg`; `""`, `"/"` give `b` itself.
  - `resolve_refuses_traversal`: each of `/../x`, `/a/../../x`, `/%2e%2e/x`, `/a/%2E%2E/x`, `/a\\b`, `/a%00b`, `/a%5cb`, `/%ff` is `Err(Forbidden)`; `/%252e%252e/x` resolves to a literal directory named `%2e%2e` (decoded once) and is `Ok`.
  - `contained_rejects_symlink_escape` (a temp dir with a symlink to `/` inside): `contained` is false for a path through the link.
  - `etag_is_path_size_mtime_unquoted`: `etag(Path::new("/boot/Image/a.jpg"), 123, 456) == "/boot/Image/a.jpg123456"`.
  - `range_cases` (table): size 100: `bytes=0-9` Partial 0..9; `bytes=90-` Partial 90..99; `bytes=-10` Partial 90..99; `bytes=0-999` Partial 0..99; `bytes=100-` Unsatisfiable; `bytes=5-2` Full (ignored as malformed); `bytes=0-1,5-6` Full; `items=0-1` Full; `bytes=0-99999999999999999999` Full; `bytes=-0` Unsatisfiable; size 0 with `bytes=0-0` Unsatisfiable; `If-Range` not equal to the current ETag turns any Partial into Full; equal keeps it.
  - `rate_limit_file_cases`: `Err(_)` and a missing file are `None`; `b"131072\n"` is `Some(131072)`; `b"1"`, `b"99999999999"`, `b"abc"`, `b""`, `b"\xff"` are `Some(1_048_576)`; `b"65536"` and `b"67108864"` are accepted.
  - `bucket_paces_to_the_rate`: with an injected clock, sending 10 × 32768 bytes at 65536 B/s takes between 4.5 s and 5.5 s in total of returned waits; at rate 67108864 the waits are zero.
  - `multipart_reads_the_file_part`: a well-formed body streams the `file` part to `out`, returns its filename and length; a body with no `file` part is `NoFile`; a missing closing boundary is `Malformed`; a part longer than `limit` is `TooLarge` and writes at most `limit` bytes; a filename with `/` or `\` or a leading dot is `Malformed`; the boundary string inside the file content (a prefix of it) does not end the part early.
  - `multipart_boundary_is_found`: `multipart/form-data; boundary=abc` gives `abc`; quoted boundary works; absent gives `None`.
- [ ] **Step 3: Run to see them fail:** `cd daemons/fileserver && cargo test` → fails (functions missing).
- [ ] **Step 4: Implement** each function in `protocol.rs` to satisfy its test; all arithmetic checked or saturating; no panics on any input.
- [ ] **Step 5: Verify:** `cargo test && cargo clippy --all-targets` pass.
- [ ] **Step 6: Commit:** `feat(fileserver): crate and pure protocol layer` (with the trailer).

---

### Task 2: The server, `GET`/`HEAD`, Range and the limiter

**Files:**
- Create: `src/server.rs`; Modify: `src/lib.rs`
- Test: `daemons/fileserver/tests/server.rs` (loopback, raw `TcpStream` HTTP/1.1)

**Interfaces:**
- Consumes: Task 1's `protocol` functions and constants.
- Produces:
  - `pub struct Config { pub listen: SocketAddr, pub image_root: PathBuf, pub tmp_root: PathBuf, pub idle: Duration /* 5 s */, pub max_conns: usize /* 16 */, pub max_requests: usize /* 5 */, pub rate_reread: Duration /* 20 s */ }` with `Config::upload_dir(&self) -> PathBuf` (`<tmp>/zwo/Image`) and `rate_file(&self) -> PathBuf`.
  - `pub struct Handle { pub addr: SocketAddr }` with `pub fn stop(self)`; `pub fn serve(cfg: Config) -> std::io::Result<Handle>` binds, spawns a blocking accept loop (stop wakes it by connecting to itself), thread per connection capped at `max_conns` (the accept loop waits for a free slot; further clients wait in the backlog).

- [ ] **Step 1: Write the failing integration tests** (`tests/server.rs`, helper `Rig` making temp image and tmp roots and a `get(raw_request) -> (status, headers, body)` reader):
  - `a_file_is_served_with_the_pinned_headers`: 200; `Content-Type: application/octet-stream`; `Accept-Ranges: bytes`; `Content-Length` = size; `ETag` equals `etag(resolved path, size, mtime)` with no quotes; body identical.
  - `head_is_get_without_a_body`: same headers, `Content-Length` of the file, zero body bytes.
  - `a_missing_file_is_404_with_the_text`: body exactly `File not found`, `text/plain`.
  - `traversal_is_refused` (every Review Focus 1 string, over the wire, plus a file one directory above the root that must not be returned): `403` with body `Access forbidden`, or `404`.
  - `a_directory_is_404`: `GET /` and `GET /MyWorks` give `404 File not found`.
  - `ranges_over_the_wire`: `bytes=2-5` gives `206`, `Content-Range: bytes 2-5/N`, 4 body bytes; `bytes=-3` the last 3; out of range `416` with `Content-Range: bytes */N`; two ranges give `200` full; a wrong `If-Range` gives `200` full, the right one `206`.
  - `keepalive_allows_five_requests_then_closes`: six requests on one connection; the fifth response carries `Connection: close` (or the sixth write fails) and the sixth is not served.
  - `an_idle_connection_is_closed` (with `idle` set to 300 ms in the Rig): no request, closed within about twice that.
  - `a_head_dribbled_one_byte_at_a_time_is_dropped_and_others_are_served` (Review Focus 2): the slow client is closed at the timeout while a second client is answered promptly.
  - `an_oversized_head_is_431_and_a_malformed_one_400`.
  - `at_most_16_connections_are_served_at_once`: with `max_conns` 2 in the Rig, a third connection gets no answer until one of the first two closes, then is served.
  - `a_client_that_stops_reading_frees_its_slot` (write timeout; a large file, the client never reads).
  - `the_rate_limit_file_is_obeyed`: the rate file set to `65536`; a 200 KiB download takes at least 2 s; removing the file (after `rate_reread`, set to 200 ms in the Rig) makes the next download fast; an out-of-range value uses 1048576.
  - `a_short_read_closes_the_connection` (a file truncated mid-download).
  - `nothing_is_written_to_the_image_root`: the root's file listing and mtimes are unchanged after all of the above.
- [ ] **Step 2: Run to see them fail** (`serve` missing): `cargo test --test server`.
- [ ] **Step 3: Implement `server.rs`:** per connection, read bytes until `httparse::Request::parse` is `Complete`, with the head and header caps (`431` beyond, `400` on `Status::Partial` after the cap or a parse error); the route table of design §5.2 (this task: `GET` and `HEAD` for every path, `404 File not found` otherwise); `resolve` then `contained` then open; the response writer sends the body in `CHUNK` pieces through the `Bucket` when a rate is set; a `Handle`-owned stop flag. Timeouts through `set_read_timeout` and `set_write_timeout`.
- [ ] **Step 4: Run the tests** until all pass; mutation-check by temporarily breaking (a) the `contained` call, (b) the keep-alive count, (c) the `If-Range` comparison, (d) the rate-file range: each must fail a named test; restore.
- [ ] **Step 5: Verify** `cargo test && cargo clippy --all-targets` (the full run three times in a row, to catch a flaky test).
- [ ] **Step 6: Commit:** `feat(fileserver): HTTP server with GET/HEAD, Range and the download limiter`.

---

### Task 3: Uploads and `upload.txt`

**Files:**
- Modify: `src/server.rs`; Create: nothing new in `src/`
- Test: `tests/server.rs` (more tests), `tests/fuzz.rs`

**Interfaces:**
- Consumes: Task 1 (`resolve`, `contained`, `read_file_part`, `multipart_boundary`, `MAX_UPLOAD_*`), Task 2 (`Config`, the connection loop, `upload_dir()`).
- Produces: the routes `PUT /ai_process/(.*)`, `POST /ai_process`, and `GET /ai_process/(.*)` over the upload dir with the `/boot/Image/ai_process/upload.txt` fall-through of design §5.6; at start `serve` deletes only the regular files named `.upload-*` in the upload dir.

- [ ] **Step 1: Write the failing tests** (`tests/server.rs`):
  - `put_stores_a_file_and_get_returns_it`: `PUT /ai_process/a.bin` with `Content-Length` → `200` empty `text/plain`; `GET /ai_process/a.bin` returns the bytes; the file is in the upload dir.
  - `put_is_atomic`: the connection is cut after half the body: no `a.bin`, no `.upload-*` left.
  - `put_traversal_is_403_and_writes_nothing`: `/ai_process/../x`, encoded forms, `/ai_process//etc/x`: `403 Access forbidden`, and nothing outside the upload dir changed.
  - `put_nested_paths_create_directories_inside_the_upload_dir_only`.
  - `put_caps`: `Content-Length` over 64 MiB is `413` before reading the body; a body longer than it declared is cut at the declared length and the rest is not stored; a lying small `Content-Length` with a large body is not stored beyond it; the directory total over 128 MiB (the Rig sets the caps small) is `413` and removes the temporary file.
  - `framing_is_strict` (Review Focus 4): `Transfer-Encoding: chunked` is `501`; both `Content-Length` and `Transfer-Encoding` is `400`; two different `Content-Length` values is `400`; a missing `Content-Length` on PUT/POST is `411`; `Expect: 100-continue` is answered with `100 Continue` before the body is read.
  - `post_multipart_stores_the_file_part`: `200`; the stored name is the part's filename; a missing field is `400` with body `No file uploaded`; a bad boundary `400`; a filename with a separator `403`; oversize `413`.
  - `concurrent_uploads_of_the_same_name_leave_one_complete_file` (Review Focus 5): eight threads PUT different bodies to one name; the result is exactly one of the bodies, never a mixture, and no `.upload-*` remain.
  - `upload_txt_resolution`: present in the upload dir is served; absent there but present at `<image_root>/ai_process/upload.txt` is served from there; absent in both is `404 File not found`.
  - `startup_clears_only_stale_temporaries`: `.upload-x` files are removed, a normal file and a directory are kept.
  - `uploads_never_touch_the_image_root` (the same listing check as Task 2).
- [ ] **Step 2: Write `tests/fuzz.rs`:** a deterministic generator (xorshift, fixed seed) feeds 20,000 random and truncated heads (plus mutations of valid ones) to a connection against a live `serve` and 20,000 random bodies to `read_file_part`; assert no panic, no hang beyond the timeout, and the daemon still answers a normal request afterwards. (Fails first because the upload routes are missing; the fuzz part may pass early, which is fine: it guards Task 3.)
- [ ] **Step 3: Run to see the new tests fail.**
- [ ] **Step 4: Implement** the routes in `server.rs`: body read exactly `Content-Length` bytes into `<upload_dir>/.upload-<pid>-<n>` with the per-file and directory caps counted on bytes actually received, then `rename` to the final name (the directory total counted under a mutex); `read_file_part` for `POST`; the `Expect` handling; the fall-through for `upload.txt`.
- [ ] **Step 5: Verify** all tests, clippy, and mutation checks: (a) the temporary-file rename removed, (b) the byte cap counting the declared length instead of received bytes, (c) the framing checks removed: each must fail a named test.
- [ ] **Step 6: Commit:** `feat(fileserver): uploads, upload.txt and the fuzz pass`.

---

### Task 4: `main`, the unit, the image and the wiring tests

**Files:**
- Modify: `daemons/fileserver/src/main.rs`; `os/build.sh`; `daemons/README.md`; `os/README.md`
- Create: `daemons/fileserver/README.md`; `os/overlay/etc/systemd/system/freestar-fileserver.service`; `tools/tests/test_fileserver_daemon_wiring.py`; `tools/tests/test_fileserver_blackbox.py`

**Interfaces:**
- Consumes: Task 2's `serve`, `Config`, `Handle`.
- Produces: the binary `freestar-fileserver --listen ADDR --image-root DIR --tmp-root DIR` (defaults per Global Constraints); the unit; `/usr/lib/freestar/freestar-fileserver` in the image, unit enabled.

- [ ] **Step 1: Write the failing pytest tests.**
  - `test_fileserver_daemon_wiring.py` (mirroring the updater's): the unit has `Before=freestar-stock-world.service`, `After=` `boot-Image.mount` and `home-pi.mount`, `Type=notify`, `NotifyAccess=main`, `User=pi`, `AmbientCapabilities=CAP_NET_BIND_SERVICE`, `CapabilityBoundingSet=CAP_NET_BIND_SERVICE`, `NoNewPrivileges=yes`, `ProtectSystem=strict`, `ReadWritePaths=` exactly the upload directory, `ExecStartPre=+` that creates it owned by `pi`, `Restart=always`, `StartLimitIntervalSec=0`; no `network-online`; `build.sh` installs the binary 0755 at the path, cross-builds `--release --locked --offline --target armv7-unknown-linux-gnueabihf`, mounts `/daemons` read-only (already true), and enables the unit; the crate builds from vendored sources only; the READMEs mention the daemon; the daemon sends `READY=1` after `serve`.
  - `test_fileserver_blackbox.py`: builds the binary (`cargo build`), runs it on a free loopback port with temp roots, and with `http.client`: downloads a file and compares sha256; sends a Range request; gets `403` for `/../`; PUTs to `/ai_process/x` and reads it back; checks the response headers match design §5.2 (a table in the test).
- [ ] **Step 2: Run to see them fail.**
- [ ] **Step 3: Implement.** `main.rs`: arguments, the same bind-retry loop (40 × 500 ms) and `notify_ready()` as the updater's `main.rs` (a copy; a comment says a third daemon should factor it out). The unit: modelled on `freestar-updater.service`, adding the lines above; `ExecStartPre=+/bin/sh -c 'mkdir -p /run/freestar/stock-tmp/zwo/Image && chown pi:pi /run/freestar/stock-tmp/zwo /run/freestar/stock-tmp/zwo/Image'`. `os/build.sh`: a second `cargo build` for the crate, the install line, and the unit added to the `systemctl enable` list. `daemons/README.md`: a table row (`built, host-tested; not yet run on the unit`) and the "Not started" line updated. `daemons/fileserver/README.md`: what it does, flags, tests, the deviations of design §5 in a list, the status line. `os/README.md`: a section "The file server daemon" saying port 80 is held before the stock world.
- [ ] **Step 4: Run** `cd tools && uv run pytest -q tests/test_fileserver_daemon_wiring.py tests/test_fileserver_blackbox.py`, then the whole `uv run pytest -q` and `cd daemons/fileserver && cargo test`.
- [ ] **Step 5: Build the image and inspect it.** `os/build.sh out/p2 out/os-f` on a clean tree after committing the code (a dirty tree gives a `-dirty` version); check with `unsquashfs -ll` that `/usr/lib/freestar/freestar-fileserver` is an ARM EABI5 executable, mode 0755, and that the unit is linked into `multi-user.target.wants`. Two builds of the same clean commit must hash the same (`os/check-reproducible.sh out/p2 out/repro-f`).
- [ ] **Step 6: Commit:** `feat(os): build and start freestar-fileserver before the stock world`.

---

### Task 5: The on-unit test plan (document only)

**Files:**
- Create: `docs/superpowers/plans/2026-12-07-fileserver-daemon-on-unit.md`

**Interfaces:**
- Consumes: the built daemon and image from Tasks 1 to 4; `freestar-upload` and the updater already on the unit.
- Produces: a test plan for the owner and Claude to run together (nothing here touches the scope).

- [ ] **Step 1: Write the plan** in the style of `2026-12-06-updater-daemon-on-unit.md`, with these tests and their expected results: install the image through `freestar-upload` with `enabled` set; observe bind-first on `*:80` and that the stock `zwoair_file_server` is not running or not binding, and (design open question 2) whether ZWO's side retries it in a loop (CPU over a minute); `curl` three real files from `/boot/Image` (read-only) and compare their sha256 with the file read over SSH; a Range and an If-Range request; `HEAD`; the rate limit via the flag file in the stock tmp; uploads into the tmpfs directory only and their removal after reboot; `GET /ai_process/upload.txt`; `403` for traversal attempts; confirm `/boot/Image` is unchanged (a listing before and after); confirm the owner's album still lists through SMB. Constraints: owner present, every reboot announced, no Seestar app, no imaging, p3 read back `9752a118…`, `enabled` removed at the end, results into `docs/validation/updates.md` (OBSERVED, dated).
- [ ] **Step 2: Commit:** `docs(plan): on-unit test plan for the file server`.

---

## Self-review

- **Spec coverage:** §5.1 connections (Task 2), §5.2 GET/HEAD/Range (Tasks 1, 2), §5.3 limiter (Tasks 1, 2), §5.4 PUT and §5.5 POST (Task 3), §5.6 `upload.txt` (Task 3), §5.7 other (Task 2), §6 layout (Tasks 1, 4), §7 unit (Task 4), §8 testing and fuzz (Tasks 1 to 4), on-unit validation (Task 5), phasing (task order; port 80 is only taken on the unit after Tasks 3 and 4, in Task 5's plan).
- **Type consistency:** `Config` fields, `serve`, `Handle` and the `protocol` signatures are defined in Tasks 1 and 2 and used unchanged in Tasks 3 and 4.
- **Review Focus:** items 1 to 5 each name the task whose tests pin them.
