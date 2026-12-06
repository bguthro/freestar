# Updater daemon on the unit: bind-first, an upload, a refusal

> Not an implementation plan: a test plan for the owner and Claude to run together on the
> scope, after the host work in `2026-12-06-updater-daemon.md` (Tasks 1 to 6). Results go in
> `docs/validation/updates.md` (OBSERVED, dated). Nothing here changes code unless a test fails.

**Goal:** see on the unit what host tests cannot: (1) `freestar-updater` holds 4350/4361 before
ZWO's updater can, and ZWO's side carries on harmlessly; (2) a signed Freestar release uploaded
over 4350/4361 is gated, installed and booted, with rollback intact; (3) a ZWO-format package is
refused with no state change.

**Spec:** `docs/superpowers/specs/2026-12-06-updater-daemon-design.md` (§4 bind-first, §6 testing,
§9 open questions).

## Constraints (all standing rules apply)

- Owner present for the whole session; every step that reboots is announced first.
- Never write p1 or OTP. p3 only via `freestar install` / rollback, and it must read `9752a118…`
  before and after (every release here carries the same kernel).
- No ZWO firmware package is ever uploaded: the spec warns against exercising that path, and the
  "ZWO-format" test file is a dummy we build (a bzip2 tar with `update_package.sh`, `asiair.deb` and a
  random 128-byte trailer, like the gate's own test fixture), containing no ZWO code.
- No slews, no imaging, **no Seestar app** (it forces a firmware upgrade). Do not run ZWO's updater.
- Never hand over a command whose effect depends on Freestar versus stock; state first (`findmnt /`),
  and change nothing after a command is handed over.
- Passive reads only on ZWO's own ports (4700). Ask before even that: the owner interrupted it once.
- Scope-side reads of ZWO scripts are for a researcher only; here we observe processes, ports and
  logs, never script text.

## Task A: the upload client (host, TDD, no scope)

The spec's protocol needs a client of our own (we do not read or use the research repo's).

- [ ] `os/update/freestar-upload HOST PKG [--port 4350 --upload-port 4361]`, stdlib Python:
  connect 4350 (read the `Version` greeting) and 4361, send `begin_recv`
  (`file_name` `air`, `run_update` true, `file_len`, `md5`), stream the file, print each event
  (`Receive`, `Update`), exit 0 only on `Update` `restart server` or the connection dropping after it.
  A heartbeat `test_connection` every 3 s while waiting (the app does).
- [ ] Tests first in `tools/tests/test_freestar_upload.py`, against the real daemon built by
  `cargo build` with a fake `freestar`/`systemctl` (reuse the conformance harness): good release,
  refused package, bad MD5 never sent (client computes it), daemon absent (clear error).
- [ ] Commit: `feat(update): freestar-upload, a client for the updater protocol`.

## Task B: the next release (host)

- [ ] Ask the owner to approve the tag. Then `git tag v0.3.1`, `os/build.sh out/p2 out/os-v`,
  `uv run --with cryptography python os/update/freestar-release build --root out/os-v/root-0.3.1.sqfs
  --zimage out/p3ci/zImage --out out/pkg`, `freestar-release verify` with the public key.
  Expected: `OK 0.3.1`, about 110 MB. (Do this after the version has the daemon in it: the root
  must carry `freestar-updater`.)

## Task C: install it the real way, then look at the ports (owner present)

- [ ] State: stock (`findmnt /` is p6), `/freestar`: `current` R1 confirmed, `previous` R2.
  Arm one boot (`touch ~/freestar/boot-freestar`), announce, reboot into Freestar R1.
- [ ] Under Freestar: set `enabled` (so the install's reboot lands in Freestar, the lesson of
  2026-12-06), `scp` the package, `sudo freestar install PKG`. Expected: gate passes,
  `pending: yes`, `previous` R1, reboot into 0.3.1, `FREESTAR 0.3.1 (try 1)`, confirmed within a minute.
- [ ] Bind-first, observed: `ss -ltnp` shows `freestar-updater` on `*:4350` and `*:4361`;
  `systemctl status freestar-updater`; journal since boot. Is ZWO's `zwoair_updater` running in the
  stock world (`ps`)? If not, what its start path logged (`/tmp` and the world's logs, **names and
  exit status only**). CPU of the stock world's idle daemons over a minute (`top -b -n 2`): does ZWO's side
  retry the updater in a loop? Record the answer as design open question 2.
- [ ] Passive greeting: `python3 -I -c` connect 4350, read one line, close. Expected the `Version`
  line with `name` `ASI AIR updater` from our daemon. (4700 only if the owner says yes.)

## Task D: an upload end to end, and a refusal

- [ ] Build a second release (version `0.3.2-test`, never tagged: `freestar-release build` with a
  fresh root is not needed, re-sign a copy of the same root under a new version, if the packer
  allows; else use `0.3.1` again as a no-op reinstall and note it). Upload with `freestar-upload`
  from the host. Expected: `Receive complete`, `Update` `copy file`, `write disk`,
  `restart server`, the unit reboots into it, `pending` then confirmed, `previous` is 0.3.1, p3
  `9752a118…`. Time the whole thing.
- [ ] The dummy ZWO-format package: expected a failing `Update` with the ZWO reason, no state
  change (`freestar status` identical before and after), nothing left in
  `/run/freestar/system/upload/`, a `REFUSED` line is not required (the daemon only reports).
- [ ] A package with a wrong MD5 (flip a byte after computing it): `md5 verify_fail`, nothing installed.
- [ ] Pull the cable mid-upload (stop the client at 50%): `recv timeout` within about 10 s, the
  staging file removed, a new upload works.
- [ ] The app question (design open question 4) is **not** tested: it needs the app.

## Task E: leave it tidy and write it down

- [ ] End state: stock default (`enabled` removed), 0.3.1 or 0.3.2 current and confirmed, previous
  kept, p3 `9752a118…`, p1/p2/p4 unchanged.
- [ ] `docs/validation/updates.md`: a section "The updater daemon on the unit", each row dated, with
  the evidence lines; answers to design questions 1 (firmware number, only if read), 2, 3.
- [ ] Update `daemons/updater/README.md` status and `daemons/README.md` table to "run on the unit".

## Review focus

- A client that sends `begin_recv` and never opens 4361: 524 within a second (host-tested).
- Power loss during an install: the same as any ordinary boot, stock unless `enabled` (the P3 rule).
- The daemon restarting under systemd mid-upload: staging cleared at start, the client sees the
  connection drop and retries.
