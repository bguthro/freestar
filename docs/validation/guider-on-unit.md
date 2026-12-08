# freestar-guider on the unit (OBSERVED 2026-12-08)

Plan: `docs/superpowers/plans/2026-12-08-guider-daemon-on-unit.md`, Tasks 3 and 4. Owner present. Release `0.3.1-94-g3885e0f`
(built from commit `3885e0f`), installed with `freestar-upload` over a Freestar boot (the previous release was `0.3.1-62`); it
confirmed itself (`pending: no`, `tries: 0`). Names and booleans only; no coordinates or serial values are recorded.

## The five checks (Task 3)

1. **One `zwoair_guider`, and it is the stub.** `pgrep -x zwoair_guider` found one process, `comm=zwoair_guider`, whose
   `exe` is `dash` (the script) and whose command line is `/bin/sh /home/pi/ASIAIR/bin/zwoair_guider -H`. The 4400, 4040 and
   4030 listeners all belong to `freestar-guider` (pid 404, `exe=/usr/lib/freestar/freestar-guider`). `/dev/ttyS3` is held by
   `freestar-guider` only. The stub is an overlay bind at `.../stock-world/home/pi/ASIAIR/bin/zwoair_guider`.
2. **The watchdog never started a real guider.** Not shown by its own text: that output was not found in the journal or in
   `/tmp/zwo/log`. Shown by the process list: one `zwoair_guider` process, the stub, from boot to the checks; the guider
   service had `NRestarts=0`.
3. **The imager connects.** `log_imager.txt`: `connect localhost:4400`, `ConnectPort connect 4400 ok` on the first try (no
   `Connection refused`, so the order worked), then `CbConnectGuider eqmode=0`. `eqmode=0` is because the mount was left in
   alt-az mode by an earlier capture (`scope_get_mode` is `alt_az`, not `eq`); it is not a fault.
4. **Kill and restart.** `kill -9` of `freestar-guider`: 4400 was down 2.27 s (`RestartSec=2`), `NRestarts=1`, a new pid
   owned all three ports, and the imager retried twice (1 s apart, `connect 4400 fail`) and then logged `connect 4400 ok`.
5. **No real guider all boot.** Only the stub ever carried the name, so ZWO's guider never ran (no second process, no second
   claim on 4400, 4040, 4030 or `ttyS3`).

## Finding: the serial line was not configured (Task 4)

The read-only getter comparison against the stock replies (`guider-reference.md`) gave **9 of 18 identical**; every request that
needed the mount answered `519 FD read error`. `stty -F /dev/ttyS3` showed **9600 baud, cooked mode**. The design had assumed the
system leaves the line at 115200 (the stock guider sets it). With ZWO's guider not running nothing did. Fix
(`daemons/guider/src/mount.rs`, `configure_line`): raw mode, 115200 8N1, set at every open, with a Linux test on a
pseudo-terminal. The wiring test that had pinned the opposite is rewritten.

With the fixed binary run by hand in place of the service (cross-built, copied to `/tmp`, removed afterwards): **18 of 18 getters
identical** to the stock replies, apart from `scope_get_mode`, which is `alt_az` as expected (compared as such). Also answered:
`scope_get_horiz_coord` (2 numbers), `scope_get_track_state`, `scope_get_time`. Not answered: `scope_get_ra_dec`,
`scope_get_axle_coord`, `get_func_state` (103, not built; stock answers them).

My slip: the cleanup `pkill -f` matched its own shell, so the service stayed stopped for about a minute until restarted by hand.
