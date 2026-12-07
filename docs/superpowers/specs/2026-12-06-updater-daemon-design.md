# Freestar updater daemon: the first open replacement for a ZWO daemon

Status: approved by the owner 2026-12-06. Built and host-tested (plan `docs/superpowers/plans/2026-12-06-updater-daemon.md`, Tasks 1 to 6); run on the unit 2026-12-06 (`docs/superpowers/plans/2026-12-06-updater-daemon-on-unit.md`, results in `docs/validation/updates.md`: bind-first, a real upload, the ZWO-format refusal, a wrong MD5 and a stalled upload all behaved as designed; open question 2 answered, no retry loop).
Labels as elsewhere: READ (spec or code read), OBSERVED (date), INFERRED,
unresolved. The wire facts come only from `seestar-spec`
(`spec/updater/`, `catalog/updater/`, CC0); no ZWO binary, decompilation or
ZWO script was read for this design (clean room, D4).

## 1. Intent

Releases reach a running Freestar scope through the port ZWO's app already
uses, 4350 (JSON control) and 4361 (raw upload), served by **our own program**
instead of ZWO's `zwoair_updater`. Today ZWO's updater runs in the stock world,
and an upgrade it performs there half-applies (2026-12-06,
`docs/validation/updates.md`). Our daemon ends that: it receives an upload,
hands it to our gate and installer, reports progress in ZWO's event format, and
refuses ZWO packages. It is also the first piece of the main design's
"application layer" (daemons replaced one at a time, clean-room, from
`seestar-spec`), chosen because it is the smallest (8 methods, 3 events).

Why now: it removes the need for the bootstrap's verification shim and the
planned `run_update_pack.sh` replacement (design §7, Tasks 1 and 7), and it makes
the app's "Update Firmware" harmless under Freestar, which is better than the
read-only `/tmp/zwo/update` block of 2026-12-06.

## 2. Goals, non-goals, anti-goals

**Goals**
- G1: serve the legacy upload flow on 4350/4361 exactly as the spec describes
  (`begin_recv`, `stop_recv`, `test_connection`; events `Version`, `Receive`,
  `Update`), so existing clients (`install_firmware.py`-style tools, the app)
  see a normal updater.
- G2: a Freestar release uploaded this way is checked by the existing gate
  (`freestar_update.gate`) and installed by the existing installer, then the
  unit reboots into it, as `freestar install` does today.
- G3: a ZWO package is **refused** cleanly (design §7.5 default): logged, a
  failing `Receive`/`Update` to that client, nothing written outside our staging.
- G4: written in **Rust**, one static binary, memory-safe on a port that admits
  any peer.
- G5: the next daemons (file server, guider, imager) can follow the same
  layout, build and test pattern.

**Non-goals (this slice)**
- The OTA methods of firmware 9.75 (`ota_*`, the `OtaUpdate` event): answered
  as 9.31 does (error 103, method not found) until the unit's firmware number is
  known and the owner wants them (§9).
- First install from a stock scope: it still uses ZWO's own updater and the
  bootstrap (design §7.3) or `install-dev.sh`; our daemon only runs under Freestar.
- The override that installs one ZWO package (§7.5 modes 1 and 2).
- Porting the gate and installer to Rust. They stay Python and are called.
- Replacing any other daemon.

**Anti-goals** (a failure even if it works)
- Reading or reproducing any ZWO binary, script or decompilation.
- Editing or hiding any ZWO file, on p5, p6 or in the stock world's view.
- A new way to lose the unit: an upload must never touch p3 or p6 except through
  the installer's own checked path.

## 3. Constraints

- Clean room: behaviour from `seestar-spec` only; each handler cites its spec
  rule (R-numbers) in a comment. A gap in the spec goes back to the spec's
  maintainers (a researcher), not to us.
- No ZWO file is patched. ZWO's start path in the stock world is unchanged.
- Runs on the host (Debian 13, armhf, systemd), not in the stock world.
- The release stays reproducible: pinned toolchain, vendored crates, the same
  root build.
- Standing rules apply: p1 and OTP never written, p3 only by the installer from
  a checked image, no home paths or serials in docs.

## 4. Approaches considered

**Language.** Rust (chosen); Python (imports `freestar_update`, no new toolchain,
fast, but the wrong precedent for the image-heavy daemons later); Go (static
and easy to cross-build, a third language with a garbage collector).
Rust's cost is a toolchain: a cross-compile for `armv7-unknown-linux-gnueabihf`
in the build container and a vendored `Cargo.lock`. Its gain is memory safety
on an open port and a single small binary. Owner's choice, 2026-12-06.

**Sharing the ports with ZWO's updater.** ZWO's start path launches
`zwoair_updater` in the stock world, and both want 4350 and 4361.
1. **Bind first (chosen, owner 2026-12-06).** Our unit starts before
   `freestar-stock-world` and holds both ports; ZWO's updater fails to bind and
   ZWO's script carries on. Patches nothing.
2. Hide ZWO's binary from the world's view: that hides a ZWO file.
3. Let both run and race: nondeterministic.

Consequence of 1 (INFERRED, to be OBSERVED): ZWO's daemon script may retry the
updater in a loop. The unit must show it is harmless (a log line, little CPU);
if not, the builder reports it and the owner chooses again (option 2, or
stopping ZWO's updater launch by another route). Option 3 cannot arise: we hold
the ports first.

## 5. Design

### 5.1 Where it lives

- Code: `daemons/updater/` (Cargo crate `freestar-updater`), host tests beside it.
- Unit: `freestar-updater.service`, `Before=freestar-stock-world.service`,
  `After=network-online.target home-pi.mount`, restarts on failure, runs as root
  (the installer needs p6 and p3). Part of the root image; started by default.
- It calls `/usr/bin/freestar install PKG --no-reboot` for the gate and installer
  (G2) and then reboots itself the way `freestar install` does, so the Python
  logic is reused, not copied. `freestar install` takes the global update lock
  already (`/run/freestar-update.lock`).

### 5.2 The protocol subset (all from `spec/updater/index.md`)

- **4350** (JSON lines; device lines end CRLF; requests LF or CRLF, R1): on
  connect send `{"Event":"Version","Timestamp":"<s.ns>","name":"ASI AIR updater"}`
  (R2). Methods: `test_connection` (reply result `"server connected!"`),
  `begin_recv`, `stop_recv` (R3, R4: result 0 always); `trigger_test_crash`: 103.
  Anything else: 103; no usable `method`: 100 (spec §Registered methods).
- **4361**: raw bytes, no framing (R6).
- **Limits** (R2a, R7b): at most 2 connections per port (a third is accepted and
  closed); 15 s of silence closes any connection; a receive idle for 10 s ends.
  We add what the spec allows a stricter implementation: `file_len` capped at the
  gate's `MAX_PACKAGE`, rejected at `begin_recv` (error 102), and one active
  transfer at a time (524, as R5b).
- **`begin_recv`**: params an object or a one-element array (R5a); `file_name`
  (letters, digits, `-`, `_`, at most 255, else 102), `file_len` (JSON integer,
  else 1 "expected param"), `md5` (string), `run_update` (JSON `true` or `false`).
  Requires the caller to hold a 4361 connection (else 524, R5b). Reply 0 only
  when the receive is armed.
- **After the upload**: bytes counted to `file_len` ends the receive; MD5 checked
  (`Receive` `md5 verify_fail` on mismatch, R7a); then the package goes to the
  gate (§5.3). `Receive` `complete` is sent when the bytes and MD5 are good,
  before the gate runs, as the spec orders it (R7).
- **Events** go to 4350 connections from the requester's IP only (spec §Events),
  each with an empty `route` array: `Receive {state}`, `Update {state, desc}`.
  `Update` markers we emit: `copy file`, `write disk`, `restart server`
  (R8; we have no mount firmware, so no `update mount FW`); failure: `state`
  `fail`, `desc` `error`, `code`, `error` (R8a shape).

### 5.3 What happens to the bytes

1. Stream to a file under `p6:/freestar/staging/` (not `/tmp`, same as the CLI),
   hashing as it goes. Refuse at `file_len`.
2. `gate.check` classifies it (`freestar` / `zwo` / `invalid`), by running
   `freestar install --check` (a new read-only flag on the CLI, §7) or by a small
   Python helper. Not reimplemented in Rust.
3. `freestar`: `Update working "copy file"`, then `"write disk"` while
   `freestar install --no-reboot` runs, then `"restart server"`, then
   `systemctl reboot` (the unit comes back as the new release, pending).
4. `zwo`: log `REFUSED`, send `Update fail` with a plain `error`
   ("ZWO packages are not installed on a Freestar scope"), delete the file.
   `invalid`: same with the gate's reason.
5. The staging file is removed in every outcome.

### 5.4 Safety

- Nothing parses the payload in Rust: the daemon only counts, hashes and passes a
  path. All archive and signature parsing stays in the already-tested gate.
- The daemon cannot write p3, p6 or `/freestar` except via `freestar install`.
- Memory and time are bounded: a fixed read buffer, the size cap, the idle
  timers, 2 connections per port.
- Logs go to the journal (`freestar-updater`), plus `INSTALL`/`REFUSED` lines to
  `/freestar/log` through the CLI as today.

## 6. Testing

- **Rust unit tests**: framing, envelope, each method's replies and error codes
  against the spec's R-rules; limits (2 connections, 15 s, 10 s) with injected
  clocks.
- **Schema conformance**: each reply and event is validated against the JSON
  Schemas in `catalog/updater/` (a test fixture reads them from a pinned copy of
  `seestar-spec`, which is CC0, vendored under `daemons/updater/spec/` with its
  commit recorded).
- **Integration test on the host**: run the real daemon against loopback
  sockets with a fake `freestar` command; upload a good package, a corrupt one,
  an MD5 mismatch, a ZWO-format package, an oversize `file_len`, a client that
  stalls, and a third connection.
- **Parity**: where the `seestar_alp` oracle can run the real updater, diff the
  greeting and the replies for the same requests. Optional; not a gate.
- **On the unit** (owner present, after v0.3.1): bind-first coexistence; an
  `install_firmware.py`-style upload of a signed Freestar package end to end
  (the first real over-the-air install); a refused ZWO package. Never a ZWO
  firmware upload, as the spec warns.

## 7. Changes to what exists

- `freestar install` gains `--check PKG` (gate only, prints the verdict kind and
  reason as one line) with a test written first. (`--no-reboot` already exists.)
- `os/build.sh`/`Dockerfile`: a Rust build stage; cross-compile for armv7;
  `cargo vendor`ed sources; the binary placed in `/usr/lib/freestar/`.
- The unit file, enabled in the image; `os/README.md` and
  `docs/validation/updates.md` gain the daemon.
- The earlier `/tmp/zwo/update` block stays as a second layer.

## 8. What is left to the builder

Crate choices (a small JSON library and an MD5 crate; no async runtime: a few
threads with blocking sockets and read timeouts is enough for four sockets),
the error-code table beyond those the spec fixes, the exact `Timestamp` format
(spec shows `"seconds.nanoseconds"` strings), module layout, and log wording.

## 9. Open questions

- **The unit's firmware number** (spec versions: 9.31, 9.75, and 10.03 for the
  imager's encryption layer). The unit reports it on 4700; a passive read of the
  greeting was not done (the owner interrupted it). It decides whether the OTA
  methods are in scope and which `begin_recv` typing rules apply (R5a vs R5a1).
  Until known, the daemon follows 9.75's stricter typing, which also accepts the
  9.31 app's requests.
- **Does ZWO's script loop on a failed updater start** once we hold the ports
  (§4)? To be OBSERVED on the unit.
- **Release signing of packages from `install_firmware.py`-style tools**: the
  spec's `update-package.sign` (ZWO's signature) does not apply to ours; the
  gate's Ed25519 manifest does. Whether a client insists on the ZWO trailer is
  unresolved; our packages carry the layout ZWO's tools expect (design §3).
- Whether the app, when it sees a Freestar scope, offers an upgrade at all:
  it compares a firmware number from the greeting on 4700 (spec R9c), not ours.

## 10. Changes since approval (2026-12-06, from the whole-branch review)

- The unit is `Type=notify`: the daemon sends `READY=1` after binding both ports (retrying the
  bind for 20 s if something holds them), so `Before=freestar-stock-world` means the ports are
  held. `Restart=always`, no start limit, `KillMode=process` (stopping the unit never kills an
  install in progress).
- `begin_recv` arms the **newest** 4361 connection from the requester's host and takes it off the
  waiting list as it does; a waiting connection watches for the client closing it.
- `run_update: false` receives and discards the file; it never gates, installs or reboots (R5c).
- Accept is blocking, not polled.
- `--check` has a 60 s limit (the process is killed and the package refused: "the package check
  timed out"). A failed `systemctl reboot` is reported as an `Update` fail after `restart server`
  and clears `busy`, so the next upload is accepted. (Both were deferred minors; fixed after the
  on-unit run.)
- Still deferred: a staging free-space check (needs a `statvfs` call, which std does not offer, so
  it would be the crate's first dependency on libc) and removing a `check-*` directory left by a
  killed `--check` (Python side).
