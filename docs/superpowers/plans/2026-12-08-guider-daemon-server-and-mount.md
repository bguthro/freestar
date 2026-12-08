# freestar-guider, plan 2 of 4: protocol, server, mount driver and bridge

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (or subagent-driven-development). Steps use checkbox syntax.

**Goal:** A host-tested `daemons/guider` crate that answers every method the stock imager sends to 4400 except the guiding workflow (plan 3), drives the mount over a serial trait, and serves the 4030/4040 serial bridge.

**Architecture:** Same layout as `daemons/image-filer` (library plus thin `main`, `freestar_sdnotify::ready()`, JSON config, `panic = "abort"` in release). Modules `protocol`, `server`, `methods`, `mount` (trait `Serial`, pty-backed fake in tests), `bridge`, `config`, `events`.

**Tech Stack:** Rust (the repo's pinned toolchain), pytest wiring tests under `tools/tests/`.

**Spec:** `docs/superpowers/specs/2026-12-08-guider-daemon-design.md`. Evidence: `docs/validation/guider-reference.md`, `guider-frame-source.md`, `guider-stock-world-without-guider.md`, `guider-imager-requests.md`, `guider-gaps-for-seestar-spec.md`. Protocol: `daemons/guider/spec/`.

## Global Constraints

- Clean room: behaviour only (bytes, texts, order, timing); no ZWO code or capture committed. GPL-3.0-or-later crate.
- Reply line exactly: `{"jsonrpc":"2.0","Timestamp":"<s>.<9 digits>","method":"<m>","result":<r>,"code":0,"id":<n>}\r\n`, error form `"error":"<text>","code":<c>` (reference, Getter replies). Events omit `jsonrpc`.
- Imager lexical tests: replies contain `"result":0`, `"result":"eq"` and `"mount_name"` written with no space after the colon.
- No polling of the mount: serial is read and written only on request (reference, Idle serial traffic).
- Unknown method: `"error":"method not found","code":103`.
- Commit and push to main; `git add` named paths; the standing commit trailer.

## Review Focus

- A client that sends partial lines, several requests in one write, lines over a size limit, or disconnects mid-reply.
- Serial timeouts or garbage replies from the mount: the daemon must answer an error, never hang or panic.
- Two clients on 4400 (imager plus the app via 4700): events go to all, replies only to the asker.
- The bridge and the driver both wanting `/dev/ttyS3`: one owner at a time, no termios on open.

### Task 1: Protocol framing and reply writer
**Files:** Create `daemons/guider/src/protocol.rs` (+tests). **Produces:** `parse_line(&[u8]) -> Result<Request, ProtoError>`, `reply_ok(method, id, result_json) -> String`, `reply_err(method, id, code, text) -> String`, `event(name, members) -> String`.
- [ ] Write tests with the exact reply texts from the reference table; run (FAIL); implement; run (PASS); commit.

### Task 2: Server on 4400
**Files:** Create `server.rs`, `main.rs`, `config.rs`. **Consumes:** Task 1. **Produces:** `Server::new(Config, Box<dyn Methods>)`, a connection cap, idle rules from the spec, event fan-out.
- [ ] Tests: partial and pipelined lines, oversize line, disconnect mid-reply, two clients; implement; commit.

### Task 3: Mount driver and getters
**Files:** Create `mount.rs`, `methods.rs`. **Produces:** `trait Serial`, `Mount::{get_equ_coord, get_state, is_moving, ...}` writing `:GR#`, `:GD#:GFR2#:GFD2#`, `:GU#`, `:GAT#`, `:GA#`, `:GZ#` as observed; the `ScopeTrack` side event.
- [ ] Tests against a pty fake mount, including timeout and garbage; implement the getters then the `scope_*` setters from `mount-serial-commands.md`; commit.

### Task 4: The imager's non-guiding requests
**Files:** Modify `methods.rs`. Answer `test_connection`, `get_connected`, `get_app_state`, `get_setting`, `set_setting`, `scan_am5`, `speed_move_ratio` (two stored scales, ratio -1 unless `sel_wide_cam`), `scope_get_mode`, `flip_calibration` (stub per plan 3), with the reference texts.
- [ ] Replay the 61 templates from `guider-imager-requests.md` against the daemon: every one gets a well-formed reply; commit.

### Task 5: Serial bridge on 4030/4040
**Files:** Create `bridge.rs`. Per `docs/superpowers/specs/2026-12-07-serial-bridge-parked.md`.
- [ ] Tests: raw 4030 echo through the pty, control on 4040, exclusive-owner handover with the driver; commit.

### Task 6: Black-box and fuzz tests, wiring test
**Files:** `tools/tests/test_guider_daemon_wiring.py`, `daemons/guider/tests/blackbox.rs`. Run the release binary on a pty; fuzz every listener and count thread panics.
- [ ] Run; fix; commit; update `daemons/README.md`.
