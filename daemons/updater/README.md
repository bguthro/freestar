# freestar-updater

Freestar's open replacement for ZWO's `zwoair_updater`: it serves the updater protocol on
TCP 4350 (JSON control and events) and TCP 4361 (raw upload), and hands a Freestar release to
Freestar's own gate and installer. Design: `docs/superpowers/specs/2026-12-06-updater-daemon-design.md`;
plan: `docs/superpowers/plans/2026-12-06-updater-daemon.md`. Wire behavior comes from
`seestar-spec` (`spec/updater/`), with rule numbers in the code's comments.

Status: run on a unit 2026-12-06 (`docs/validation/updates.md`, "The updater daemon on the unit").

## What it does

1. Greets each 4350 connection with the `Version` event (`ASI AIR updater`).
2. Answers `test_connection`, `begin_recv` and `stop_recv`; any other method (including
   `trigger_test_crash` and the firmware 9.75 `ota_*` methods) gets 103.
3. `begin_recv` arms the caller's own 4361 connection. The upload is counted to `file_len`,
   MD5 checked, and written to the staging directory (never `/tmp`).
4. `Receive complete` is sent, then `freestar install PKG --check` classifies the file:
   - a Freestar release: `freestar install PKG --no-reboot`, then `systemctl reboot`, with
     `Update` events `copy file`, `write disk`, `restart server`;
   - anything else (a ZWO package, a damaged file): a failing `Update` event with the reason,
     the file is deleted, nothing is installed.
5. Limits: 2 connections per port (a third is closed at once), 15 s of silence closes a
   connection (not a control connection while a package is being received or installed, D114), a receive idle for 10 s ends, `file_len` at most 416 MiB (the gate's cap).

It never parses a package. Not covered yet: the `ota_*` methods and `OtaUpdate` event,
aborting a running receive on `stop_recv` (it ends by its idle limit), the mount-firmware
`Update` markers.

## Layout

| Path | What |
|---|---|
| `src/protocol.rs` | request parsing, `begin_recv` validation, reply and event builders (pure) |
| `src/receive.rs` | the upload sink: size, MD5, idle limit, staging file |
| `src/install.rs` | the `Installer` trait and `CommandInstaller` (runs `freestar`, `systemctl`) |
| `src/server.rs` | the listeners, connection limits, per-host event routing |
| `src/main.rs` | arguments and start |
| `tests/server.rs` | loopback tests with a fake installer |
| `spec/` | the vendored seestar-spec catalog files used by the conformance test (CC0; `REVISION`) |

## Run and test

```sh
cargo test                       # unit + loopback tests
cargo clippy --all-targets -- -D warnings
cd ../../tools && uv run pytest tests/test_updater_conformance.py   # wire output vs the catalog
```

On the device it runs as `freestar-updater.service` (`os/overlay/etc/systemd/system/`), with
`--staging /run/freestar/system/upload --freestar /usr/bin/freestar`. All options:
`--control-port`, `--upload-port`, `--staging`, `--freestar`, `--systemctl` (a test passes a
script so nothing reboots the machine it runs on).

Never test the upload path with a real ZWO firmware package: the spec warns against it, and
the daemon refuses such a package anyway.

Events: `Version`, `Receive` and `Update` come from constructors in `daemons/events` (`updater.rs`), checked on the host against the spec's schemas; `protocol::event_line` writes them.
