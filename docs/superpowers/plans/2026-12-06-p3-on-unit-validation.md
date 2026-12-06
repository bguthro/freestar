# P3 on-unit validation: rollback, watchdog, stock-once, Wi-Fi write-back

> Not an implementation plan: a test plan for the owner and Claude to run
> together on the unit. Nothing here changes Freestar's code unless a test
> fails. Results go in `docs/validation/updates.md` (OBSERVED, dated).

**Goal:** see, on the unit, the four P3 safety mechanisms that so far only
host tests cover: (1) the 10-minute watchdog, (2) automatic rollback after two
unconfirmed boots, (3) stock-once for a confirmed release that keeps failing,
(4) Wi-Fi write-back to p5. Success means a tester can be told "a bad update
rolls itself back" on evidence.

**Spec:** `docs/superpowers/specs/2026-12-04-userspace-os-design.md` (§5 boot
counter, §7 updates); behaviour as coded in `os/initramfs/init`,
`os/overlay/usr/lib/freestar/confirm-timeout.sh`, `os/update/freestar_update/`.

## Constraints (all standing rules apply)

- Owner present for the whole session; each step that reboots is announced first.
- Never write `uboot` (p1) or OTP. p3 is written only by `freestar install` and
  by rollback, both from a saved image checked against its sha256. p3 must read
  `9752a118…` before and after (every release here carries the same kernel).
- No slews, no imaging, no Seestar app. Do not run ZWO's updater.
- Commands handed to the owner must mean one thing: state is stated first
  (`findmnt /`), and nothing changes state after one is given.
- Never print Wi-Fi keys; compare network names and hashes only.
- Fallback if a boot does not come back: wait 5 minutes, then power-cycle; with
  no `boot-freestar` or `enabled` the next boot is stock.

## Why a particular order

- Rollback writes `roots/<previous>.boot.img` to p3; `install-dev.sh` does not
  save one. So the releases for this test go in with `freestar install PKG`
  (the real path), run under Freestar.
- The watchdog and rollback count boots that *try Freestar*. After the first
  reboot nothing is armed, so `enabled` must be set for the unattended part
  (and removed afterwards).
- A release is made "unconfirmable" without touching its code: a drop-in in its
  own writable layer (`overlays/<ver>/upper/etc/systemd/system/
  freestar-confirm.service.d/`) that fails `ExecStartPre`. It lives only in that
  release's overlay and is discarded with it.

## Task 1: Two real builds and signed packages (computer only, no scope)

- [ ] Commit this plan. Build **R1** from that commit: `os/build.sh out/p2
  out/os-r1` (version `0.3.0-<n>-g<sha7>`, shown in the log). Commit nothing
  else, then build **R2** after one more docs commit (the results stub), so the
  two roots differ by version only, which is the point.
- [ ] Packages: `os/update/freestar-release build --root out/os-r1/root-<v>.sqfs
  --zimage out/boot-b-9752.img --out out/pkg` (key `~/.config/freestar/`,
  not read by Claude beyond signing). Same for R2.
- [ ] `freestar-release verify` each with the public key.
  Expected: `OK <version>` twice; package sizes about 110 MB.

## Task 2: Install R1 over 0.3.0 and confirm it (one armed boot)

- [ ] State: stock, `findmnt /` is p6. `touch ~/freestar/boot-freestar`, reboot.
- [ ] Under Freestar: `scp` R1, `sudo freestar install R1.iscope.sign`.
  Expected: gate passes, `pending: yes`, `previous 0.3.0`, the unit reboots
  itself into R1, `FREESTAR <R1> (try 1)`, confirms within a minute,
  `pending no`, `tries 0`, p3 `9752a118…`.
- [ ] `freestar status` prints the real `previous` (it printed `None` before:
  record what it shows now).

## Task 3: Watchdog and automatic rollback (unattended, about 25 minutes)

- [ ] **Code first (host, TDD):** `freestar install PKG --no-reboot`, like
  `rollback` already has. A test that fails first: install with the flag
  switches state and does not call reboot. Commit, rebuild nothing: the flag is
  in the CLI, which lives in the root, so R1 must be built after this commit
  (do this before Task 1's builds, or rebuild R1/R2).
- [ ] Under Freestar R1 (check `cat /run/freestar/system/current` says R1;
  `findmnt /` is the overlay): `touch /home/pi/freestar/enabled`.
- [ ] `scp` R2, then `sudo freestar install R2.iscope.sign --no-reboot`;
  write the block into R2's own layer,
  `/run/freestar/system/overlays/<R2>/upper/etc/systemd/system/freestar-confirm.service.d/block.conf`
  containing `[Service]` and `ExecStartPre=/bin/false`; then `sudo systemctl
  reboot`. Expected before the reboot: `pending yes`, `previous R1`, `tries 0`.
- [ ] Boot 1 (R2, try 1): reachable on the network, `freestar-confirm` fails by
  design, `pending yes`. After 10 minutes the watchdog logs
  `UNCONFIRMED timeout: <R2> not confirmed 10 min after boot; rebooting` to
  `/freestar/log` and reboots.
- [ ] Boot 2 (R2, try 2): the same, 10 minutes later.
- [ ] Boot 3: `tries 2` and `pending`: expected `ROLLBACK <R2> -> <R1>` in
  `boot.log`, p3 rewritten from `roots/<R1>.boot.img` (read back), reboot into
  R1, `current R1`, `previous R2`, `pending no`, `tries 0`, confirmed, p3
  `9752a118…`.
- [ ] Remove `enabled`. Record the timeline from `boot.log` and `/freestar/log`.

## Task 4: Stock-once (one armed boot, then one more)

- [ ] On stock (`findmnt /` p6): set `tries` to `2` with `pending` absent
  (`remount,rw`, write, `remount,ro`, same as the dev installer does), then arm.
- [ ] Expected: `boot.log` `FALLBACK confirmed release failing: <R1> (stock this
  boot only)`, stock userspace up (Raspbian, no `/run/freestar`), `tries` file gone.
- [ ] Arm again: Freestar R1 boots (`try 1`), confirms, `tries 0`: the failure
  did not switch Freestar off.

## Task 5: Wi-Fi write-back (under Freestar R1, then stock)

- [ ] Before: record the SSIDs listed in `/home/pi/wpa_supplicant.conf` and its
  sha256 (names and hash only); copy it aside on p5.
- [ ] Trigger the path unit with a harmless save: `wpa_cli -i wlan0 save_config`
  (rewrites the run copy with the same networks).
- [ ] Expected: `freestar-wpa-writeback.service` ran; p5's file still lists the
  same SSIDs; only keys stock understands (no `mesh_fwding`, no new globals).
- [ ] Reboot to stock unarmed: wlan0 joins the home network.

## Task 6: Leave it tidy and write it down

- [ ] End state: stock default (`enabled` absent), R1 current and confirmed,
  R2 previous, p3 `9752a118…`, p1/p2/p4 unchanged.
- [ ] `docs/validation/updates.md`: replace "Not exercised on the unit:" with
  the observed results, each row dated, with log lines. Any failure becomes a
  finding with a test before it is fixed.
- [ ] Update `os/README.md` if the watchdog or rollback timings or messages differ
  from what it says.

## Review focus (what the host tests did not show)

- A rollback when `previous`'s `.boot.img` is the same bytes as p3: writes are
  skipped or idempotent, and the read-back check still runs.
- Power loss during the 10 minutes: an ordinary boot, stock unless `enabled`.
- `freestar install` while the current release is itself unconfirmed: refused
  (README says so); not re-tested here.
- Clock: the unit's time under Freestar was 5 hours behind stock's on 2026-12-06
  (journal 03:23 vs the real 08:23). The watchdog uses a monotonic timer, so it
  is unaffected, but log timestamps in this test will not match wall time.

## Progress log

- 2026-12-06: `install --no-reboot` added (`8e38b3e`). The zImage to package is
  `out/p3ci/zImage` (its kernel is the one inside the boot image `9752a118…`;
  `out/p3i/zImage` gives a different boot image). R1 built at `8e38b3e`.
- 2026-12-06: Tasks 1 to 6 run with the owner present. Watchdog, rollback,
  stock-once and write-back observed; results and findings in
  `docs/validation/updates.md` ("The safety mechanisms on the unit"). The plan
  lacked one step: arm a boot (or set `enabled`) before an install that
  reboots, or the reboot goes to stock.
