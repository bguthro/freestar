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

## After the fix: release `0.3.1-96-gf930789` (image `0.3.1-95-ga88eef9`, the fix commit)

Installed with `freestar-upload` (confirmed: `pending: no`, `tries: 0`; the package is named from the current git commit,
`-96`, a docs-only commit after the `-95` image it carries).

- **Direct probe of the mount** (service stopped, Python on `/dev/ttyS3` at 115200 raw): the mount answered every command
  the failing getters use, with the replies the reference records (`:GU#`, `:GR#`, `:GD#:GFR2#:GFD2#`, `:GA#`, `:GZ#`, `:GT#`, `:Gm#`
  answers `#`). So the line and the mount were fine.
- **Getter comparison against the stock replies** (18 requests, mode expected `alt_az`): **18 of 18 identical** after a service
  restart, 18 of 18 on repeats 20 s apart, and 18 of 18 on a second reboot from 48 s of uptime onward.
- **Not understood: one failing window.** On the first boot after the install, 15 of 18 matched on every run for several minutes:
  `scope_get_equ_coord` (`248 invalid buffer size`), `scope_get_state` and `scope_get_track_mode` (`519 FD read error`) failed
  the same way each time, `scope_get_mode` answered `none`, and a restart of the service cleared it at once. It did not
  reproduce on the next boot. At 27 s of uptime on that second boot every mount getter failed (the mount is not ready that
  early). The pattern (replies shifted by one, then fine after a restart) suggests the daemon's reply stream got out of step
  with the mount during start-up, not a configuration fault. No `strace` exists on the Freestar boot, so the bytes of that
  window were not captured. **Mitigation (commit after `a88eef9`, test `a_late_reply_to_a_timed_out_request_is_not_taken_for_the_next_answer`, RED→GREEN):** the daemon now discards bytes already waiting on the line before each exchange, which reproduces and removes the one-behind shift in a test. Not yet on the unit, and not proven to be the cause of the window; **open:** a trace switch that logs command text and reply shape for the next occurrence.

## Goto after the stale-byte release (`0.3.1-98-g9d5f567`), 2026-12-08, owner present

- **Getters:** 18 of 18 identical to stock, right after the reboot.
- **The mount's clock reads 2000-01-01 after a power cycle** (`scope_get_time` answered `2000-1-1T0:1:40`). Stock sets it
  from the app. A goto with that clock would aim from the wrong sidereal time, so the daemon-side `scope_set_time` was
  sent first (answered 0, read back correct to the second).
- **Sun check** (host clock, the site's private coordinates kept off the record): Sun up at about 18 degrees altitude; target
  chosen 122 degrees from it, at 40 degrees altitude on the opposite side. Gate: 90 degrees or more, else stop.
- **The goto was refused.** `scope_goto` answered `207`. By hand with the service stopped: `:CD#` 1, `:Sr#` 1, `:Sd#` 1, then
  **`:MS#` answered `e7#`**, with status `nNHZ010404000` (not tracking, home). No slew started. `e7` is not in the
  reference or the spec (the spec's `:MS#` codes are 0 accepted and the below-horizon refusals); the mount reads altitude
  -89.8 and `scope_get_track_state` says `mount sync failed 502`, so a likely cause is that the mount is not yet
  aligned or initialized after the power cycle. **Not established.** No park was run (it needs a goto first to be a test).

### Follow-up: what did not clear the `e7`

The spec's error table (`mount-serial-commands.md` R15) says `e7#` is code 502, `mount sync failed`; the daemon answers 207 for it
instead (to fix, with a test). The imager's own log shows the same 502 from the start. Tried, each read back afterwards:
`scope_set_time` from host UTC (clock was 2000-01-01), `scope_set_eq_mode {"equ_mode":false}` (the step that preceded the
working goto in capture G), and `scope_park` (completed; state `none`). **`scope_get_track_state` still says `mount sync failed`
and `scope_goto` still answers 207.** Not tried, because they are unobserved and could mis-align the mount: `:CM#` (sync) at home
(refused below the horizon in capture H) and `:CR#` (the spec's inferred reset). Untested guess: the stock guider's `-H` flag
does something at start-up that clears this, which this daemon does not do. Next: watch a stock boot (no app) to see.

## Stock boot, firmware 10.03 (no app), 2026-12-08, owner present

Booted from `/dev/mmcblk0p6` with Freestar's `enabled` flag removed; the real `zwoair_guider -H` ran. Its own log
(`/tmp/zwo/log/log_guider.txt`) records every serial write and reply. Version `10.03` / `seestar-3.5`; mount firmware `:GV#` = `2.3.9`.

**The cause of the `e7` / 502: the guider's start-up sequence, which the daemon does not do.** On its own, with no client:

| Step | Serial | Reply |
|---|---|---|
| wait for the mount to boot | `:GV#` every 2 s until it answers (answered after about 6 s; the mount says `Seestar started` first) | `2.3.9` |
| identify | `:GP#` | `S50` |
| read position and status | `:GR#`, `:GD#:GFR2#:GFD2#`, `:GU#` | as usual |
| tracking check | `:GAT#` | **`e7#`** (no time or site yet) |
| | `:GVT#`, `:SH0#` | a time, `1` |
| tracking check again | `:GU#`, `:GAT#` | `e7#` |
| set time | `:SG<west offset>#`, `:SC MM/DD/YY#`, `:SL HH:MM:SS#` | `1` each |
| set site | `:St<lat>#`, `:Sg<lon>#` (the guider's own configured site) | `1` each |

After the site is set, `:GAT#` answers `e5#` (below horizon, home pose) and the track state reads `below horizon` (270), not 502.
So `e7` is what an unconfigured mount says; on my Freestar run I had set the time but never the site (the daemon had no stored
location after a restart, so `scope_set_eq_mode` re-sent nothing). **Not yet proven on the unit with the daemon**: next is
adding this start-up to the daemon from this table, then retrying the goto.
The 502 mapping for `:GAT#` already exists in the daemon (`tracking_reason`); `:MS#` answering `e7#` becoming 207 follows the spec's "other `e..#`" row for a goto, so no change is needed there. (An earlier note in this document said otherwise; that was wrong.)

The stock guider sets the time from the unit's own clock as local time with the zone offset (`+05:00`), so a unit whose clock is
UTC labeled local leaves the mount 5 hours ahead. That is the unit-clock problem already noted, not the daemon's.

### Algorithm defaults (read-only getters on the stock guider)

| Axis | Algorithm (names the getter lists) | Values |
|---|---|---|
| RA (`ra`) | hysteresis: `minMove`, `hysteresis`, `aggression` | minMove 0.1, hysteresis 0.1, aggression 0.7 |
| Dec (`dec`) | resist-switch: `minMove`, `fastSwitch`, `aggression` | minMove 0.1, fastSwitch 1, aggression 1.0 |

Other names answer `323 could not get param`.

## Start-up, goto and park on the daemon (release `0.3.1-103-g217a531`), 2026-12-08, owner present

- **Start-up confirmed as the fix.** After the reboot the daemon logged `mount start-up done (time and site set)` about 26 s after it
  began listening; `scope_get_track_state` read `below horizon` (270), as on stock, not 502; `scope_get_time` returned the correct
  UTC. (The site comes from the unit's own `/home/pi/freestar/guider.json`, mode 600; it is not in the repository.)
- **Goto:** Sun up at about 15 degrees; target 125 degrees from it at 40 degrees altitude on the opposite side (gate: 90 or more).
  `scope_goto` answered 0, event `ScopeGoto working`; after 23 s the scope read altitude 39.96, azimuth 37.36, tracking on
  (`scope_get_track_state` true), `scope_is_moving` `none`.
- **Park:** `scope_park {"equ_mode":false}` answered 0, `ScopeHome working`, then `ScopeHome complete` (`lapse_ms` 24730,
  `equ_mode` false) after 25 s; altitude -89.8, track state `below horizon`.
- Still unobserved: `dither` (needs a real star), `:SZ#`, a successful sync. Not implemented: the stock guider's `-H` go-home.

## Under a clear sky (scope outside, 2026-12-08 evening, owner present)

- Sun 19.5 degrees below the horizon; goto to a target 159 degrees from it: `scope_goto` 0, tracking on after arrival.
- **A successful sync, observed:** `:Sr` and `:Sd` answer `1`; **`:CM#` answers `N/A#`** (the LX200 form), read to `#`, not a
  one-byte `1`. The daemon had read one byte and called it a failure (207) and left the tail of the reply on the line; fixed
  (`sync_succeeds_when_the_mount_acknowledges_each_step`, `a_sync_the_mount_refuses_with_an_error_reply_maps_it_per_the_spec`).
  `e5#` is 270 and `e11#` is 209 `invalid value` (spec); the mount's position did not change on a sync to its own reported position.

### Two stacking attempts through the imager's own API (4700), scope outside, dither 50 px every 3 frames

Neither reached guiding or a dither. Both times the imager began a polar-alignment routine by itself, slewed the scope
(`AutoGoto`), ran an autofocus, and **the plate solve failed (251)**; the second run also failed the polar-alignment step (207)
and the autofocus (279). Whether the sky was the cause (cloud, haze, an obstruction, a cover) is not established.
With the request trace on (`"trace": true` in `guider.json`: method and reply code only), the imager's requests to the daemon over
about four minutes were: `scope_get_track_state` (17), `scope_get_ra_dec` (5, **answered 103**), `scope_set_track_state` (2; one
270, one 0), `scope_get_track_mode`, `scope_get_axle_coord` (**103**), `get_app_state`. No `guide`, `dither` or `loop` request was sent.
`scope_get_ra_dec` (three numbers, the third inferred to be the local sidereal time) and `scope_get_axle_coord` (two numbers,
`:GDd#` then `:GDr#`) are now implemented from the spec; `get_func_state` (answered 103) is not, because its reply shape
(no `result` or `code`) is not pinned down.

### Third attempt, with the scope raised first (it had been parked, i.e. pointing down, for the first two)

The earlier solve frame (taken from the parked pose) was pure noise: no stars, no gradient. With the scope raised by a goto to
about 40 degrees altitude first, the frames show stars, **the plate solve completed (four times)** and the imager's own
`scope_sync` was accepted (0). The run then stuck in the imager's polar-alignment (3PPA) gotos: `scope_goto` answered 207 four times
(and 0 three times), each followed by `AutoGotoStep fail 501`; `scope_get_ra_dec` was asked 45 times (103 then); and
`scope_move_left_by_angle` was asked once (103, **not implemented**). The cause of the 207s was not captured (the trace logs codes
only). Goto refusals now map per spec R18 (`e13` 527, `e3` 203, `e5`/`e6` 270) and a failed `:CD#` only logs, so the imager sees
the real code.

### Fourth attempt (release `0.3.1-111-g361347a`): the imager's requests now all succeed except one

Scope raised first, four minutes, dither 50 px every 3 frames. Requests (method and code, trace on): `scope_get_ra_dec` 118 (0),
`scope_goto` 5 (**all 0, no refusals**; the goto-refusal log stayed empty), `scope_sync` 2 (0), `scope_set_track_state` 3 (0),
`scope_get_axle_coord`, `get_flip_calibration`, `scope_get_cap`, `scope_set_track_mode`, `scope_get_pierside` (0), and
**`scope_move_left_by_angle` once, answered 103 (not implemented)**. Imager events: six plate solves completed, two failed (251,
each failing one auto-goto step); the polar-alignment routine (`3PPA`) never finished and the run never reached `guide`,
`dither` or `loop` requests. What `scope_move_left_by_angle` sends to the mount is not recorded anywhere in hand (the spec gives
the handler contract but not the serial bytes), so it was not implemented; it is the likeliest reason the routine stalls.

### `scope_move_left_by_angle`, read from the stock guider (firmware 10.03, strace on the serial line, no app), 2026-12-08

One request, `{"degree":5}` from the parked pose (alt-az mode, base rotation only). Stock replied `0`, then ran a worker:
`:GDr#` (start angle, `0.0000`), then repeated `:Rvr1440.00#` `:MTe02#` `:GDr#` about every 0.5 s (the set commands get no reply)
and read `0.0008`, `0.7156`, `2.7406`, `5.9219` degrees; at 5.9219 (>= 5) it sent `:Q#`. Events: `MoveByAngle` `start`,
`moving` with `"value":2.740600` and `5.921900` (not for 0.7156: reported when the angle has grown by a degree since the last
report is my reading of two data points), then `complete`. `scope_is_moving` answered `move` during the run, `none` after.
Overshoot is large (5.92 for 5) because the timed move keeps running between polls. Implemented as observed; the 1..=360 range
check on the request is my choice (104 otherwise), and the spec's "can move" 210 check is not implemented.

### Fifth attempt (release `0.3.1-113-g996deb7`): polar alignment now moves, then ends on `flip_calibration`

`scope_move_left_by_angle` was asked twice: the first answered 104 (the request's parameters are not recorded by the trace; likely not
an integer `degree`), the second 0 and ran (events `start`, six `moving`, `complete`). `3PPA` then reported `move1` and went on, ten
plate solves completed, then `flip_calibration` was asked with nothing calibrated, answered 207, and **`3PPA` ended `fail 207`**.
The stock 10.03 guider binary does contain `flip_calibration` (and `get_flip_calibration`, `FlipRACal`); the earlier note that the
32-bit guider lacks it is about 9.x. Ruling: with no calibration the flip is now a no-op that answers 0 (stock holds a calibration
loaded from its config; whether it would succeed or fail with none is not known). Open: the 104 on `scope_move_left_by_angle`.

### Sixth attempt, and a second stock capture (strace, no app): negative angles and `scope_fine_move`

The sixth stack run (release `0.3.1-115-gd430bbf`) **started the stack and took 7 frames** (`Stack` `start`, 7 `frame_complete`),
but `3PPA` still ended `fail 207`; `flip_calibration` now answered 0. The unhandled requests were `scope_move_left_by_angle` with
`[-15]` (refused 104: negative) and `scope_fine_move` twice (103: not implemented). From the stock guider on the parked pose:

- `scope_move_left_by_angle [-15]`: same loop as a positive angle, `:Rvr1440.00#` with the timed move **`:MTw02#`** instead of
  `:MTe02#` (the guider's own log says `axis_speed=-1440`; the serial rate is the absolute value). It stopped at 16.59 degrees
  (`:Q#`). The log line reads "moved(deg)" as a positive number. The direction the `:GDr#` reading takes was not captured (trace
  was `write` only), so the daemon takes the shortest difference as a magnitude.
- `scope_fine_move {"speed":[3,2],"dur_sec":1}`: `:GDd#` (altitude, -89.8), the guider log says "alt=85 too large", "ratio=10, speed
  x=30", then `:Rvr16.00#` `:MTe01#` `:Rvd2.00#` `:MTn01#` (x clamped to 16; the stock reply came after the move ended). The south
  and west forms for negative values, and the axis abort for tiny rates (`:Qe#` `:Qn#`, taken from the stop in `scope_speed_move`),
  are inferred, not captured. `dur_sec` outside 1..99 is refused 207 (my choice; the spec keeps zero and negatives).

### Seventh attempt (release `0.3.1-116-gb377200`): every request answered; the sky failed the plate solves

Requests (trace on): `scope_move_left_by_angle` 3 (all 0, each ran: `start`, six `moving`, `complete`), `scope_goto` 6 (0),
`flip_calibration` 1 (0), `get_flip_calibration` 2 (0), `scope_set_location` 1 (0), `scope_get_ra_dec` 80 (0); **no request was
refused and nothing returned 103.** `scope_fine_move` was not asked this run. The polar alignment (`3PPA`) went through `move1`, `delay1`,
`move2`, `delay2`, but all six plate solves then failed (251), the autofocus found no star (279) and `3PPA` ended `fail 252`
(`Initialise fail 207` follows). The last solve frame is **a smooth bright gradient, no stars**: by then the alignment had turned the
scope from azimuth 118 to about 201 degrees at altitude 40, so it was looking at something bright (a light, a wall or the Moon;
not identified). In the earlier runs the frames at the starting azimuths showed stars and solved, so this is the sky or the
surroundings, not the daemon. Still unobserved: `guide`, `dither`, `loop` and `scope_fine_move` from a real run.

### Eighth attempt (release `0.3.1-116-gb377200`), started at 65 degrees altitude: the stock stack runs end to end

Advice from the owner (a map of the yard showed roofs to the south-southwest): start higher. At altitude 65, azimuth 122, no polar
alignment was needed and **the imager's stack ran for about six minutes: 11 good frames** (`Stack frame_complete 0`) after six that
failed with `stack error 263` before the first plate solve and sync (the imager was still pointing and syncing itself; once
`scope_sync` had been accepted every frame was good). Requests (trace on, none returned 103 or an error except one goto):
`scope_get_ra_dec` 54, `scope_goto` 4 (one refused 207), `scope_sync` 5 (0), `scope_fine_move` 2 (0), `flip_calibration` 1 (0),
`get_flip_calibration` 2 (0).

**The imager's dither is `scope_fine_move` followed by `scope_sync`**, not the guider's `dither` request: with `stack_dither`
enabled (50 pixels, every 3 frames) the two fine moves came at 21:55:24 and 21:56:12, each a few seconds after a third good frame, each with a
`scope_sync` in the same second. **No `guide`, `dither` or `loop` request was sent in any run**, so in the S50's plain stack
those guider methods are not used. They stay implemented and host-tested (and observed in the stock captures), but the S50's stack does not call
them. The one refused goto (`21:51:52`, right after a sync) was refused at the target step (`:Sr` and `:Sd` answered something
other than `1`; the byte was not logged), and the imager's next goto 38 s later succeeded.

### Overnight soak (release `0.3.1-119-g7de2b48`), 2026-12-08 22:12 to 2026-12-09 01:13, owner asleep

A script on the unit (`soak.py`, which parks the scope at its deadline of 5.5 hours or on any error) ran the stock imager's
dithered stack at altitude 65 for three hours. **588 good frames**, 62 bad (the early `stack error 263` ones plus later "too few
stars" alerts); from about 01:05 good frames stopped and the sky was judged clouded or dewed, so the run was ended by hand and the scope parked
(the script's own `pkill` was matched by my remote shell and it was killed before it could park, so I stopped the view and
parked myself). Guider: **0 restarts**, resident memory about 1.1 MB after 3 hours, no refusals, no panics, every request answered 0:
`scope_get_ra_dec` 806, `scope_get_track_state` 656, `scope_sync` 224, `scope_fine_move` 213 (the dithers), `scope_goto` 12,
`scope_move_left_by_angle` 3, `flip_calibration` 1. The refused goto of the earlier run did not recur, so the byte-logging
change has nothing to report yet.

### Release `0.3.1-122-g394768c` (the review minors), scope indoors, parked, no motion, 2026-12-09

Installed and checked with static requests only: start-up done (time and site set); **18 of 18 getters identical to stock**; the serial
line reads 115200 baud; the daemon is a session leader with **no controlling terminal** (`tty_nr` 0 in `/proc/<pid>/stat`, so
`O_NOCTTY` took effect); the mount's clock reads 14:59:25 UTC with offset -5 at a unit clock of 09:59 EST, so the `time_t` change
(C long on armv7) left the start-up's clock correct. The goto, move-by-angle and fine-move paths were not exercised on this release (no
slews indoors).

### The serial bridge on the unit (release `0.3.1-122-g394768c`), read-only commands, scope parked indoors, 2026-12-09

Through **4030** (raw): `:GV#` answered `2.3.9#`, `:GP#` `S50#`, and `:GR#:GD#` sent together `03:42:21#-42*18:02#` (two replies in order).
A 4400 request made while a 4030 client was connected answered normally. On **4040**: `set_settings` with 115200 answered 0; with
9600 answered 0 and the daemon logged once "line settings stored but not applied: the line stays at the 115200 8N1 set when the device
was opened" (the line still read 115200 baud afterwards); a non-object `setting` answered 107; `disconnect` answered 0, and the next
4030 write reopened the line (`:GV#` answered `2.3.9#`). Admission was the default `open`. Not built: `signed` admission (fails closed).

### Signed bridge admission with ZWO's compatibility key (release `0.3.1-125-g8aeea46`), 2026-12-09

`guider.json` got `"admission": "signed"` and `"public_key"` pointing at the public half of the compatibility key seestar_alp uses
(derived with `openssl rsa -pubout`; the private key stays outside the repository). The client ran from the development Mac over the
LAN, so the source address was real, and signed the challenge as seestar_alp does (SHA1withRSA, base64). Results:

1. 4030 before any handshake: closed at accept.
2. `get_verify_str`: a 32-character challenge, code 0.
3. `verify_client` signed with a different (throwaway) key: code 207, and 4030 still closed.
4. `verify_client` signed with the compatibility key: code 0.
5. 4030 while that 4040 client stays connected: `:GV#` answered `2.3.9#`.
6. The 4040 client disconnects: the open 4030 connection is closed.
7. A new 4030 client afterwards: closed.

The unit was then set back to `open` (its previous `guider.json`) and 4030 answered without a handshake. The 9.75 encrypted-RPC key
envelope is not built: the reply is `0`, which seestar_alp accepts. Not exercised: seestar_alp's own client code (a script with the
same signing steps was used).

## A rate change during a timed move is ignored (2026-12-30)

Raw commands over the serial bridge, base axis only, EQ mode, arm closed, tracking off; rates read from `:GDr#`. Another developer reported
the sequence. None of these commands sent a reply.

| Sent | Seen |
|---|---|
| `:Rvr4#` `:MTe03#` | 4x for 3 s, 183" |
| `:Rvr64#` `:MTe02#`, after it ended `:Rvr4#` `:MTe03#` | 64x for 2 s, then 4x for 3 s: the new rate took |
| `:Rvr64#` `:MTw06#`, 1.5 s in `:Rvr4#` `:MTw03#` | **64x until 3 s after the second move**, 4569": the rate was ignored, the new duration was not |
| `:Rvr64#` `:MTw06#`, 1.5 s in `:Qe#` `:Rvr4#` `:MTw03#` | 64x, then 4x for 3 s, 1644": stopping first works |

Not tried: the arm (`:Rvd`), tracking on (and whether `:Qe#` disturbs it), a change of direction during a move.

2027-01-02, base, tracking off, over the raw bridge: 64x stopped with `:Qe#` and then `:Rvr8#` `:MTe06#` with no gap still ran at 63x; with
0.2, 0.6 or 1.5 s between the stop and the rate it ran at 7x to 9x. So the rate needs about 0.2 s after a stop (the `SETTLE` of `pulse.rs`).
Release 0.5.0-103 stopped without waiting: through Alpaca `MoveAxis` a change of direction took, a change of speed did not. With the wait (0.5.0-104),
on a tracking wedge, 64x to 8x to -8x to -64x each took (motor readings 65, 9, -7 and -63 times sidereal of sky motion), and tracking was
still on after rate 0.

### A lost rate after the arm has opened makes a 4 degree move (2026-12-30)

Also suggested by another developer. Base measured; `w`/`e` as sent.

| Sent | Seen |
|---|---|
| `:R9#`, `:Rvr4`, 150 ms, `#:MTw01#` | the split rate was dropped: **4.9 degrees** in 1 s |
| the same with 50 ms | 4x, 65" |
| arm opened (`:R9#` `:Mn#` `:Q#`), a goto, then `:MTw01#` with no `:Rvr` | **4.34 degrees** in 1 s: the goto does not reset the rate |

The control (`:Rvd1440#` in place of `:R9#`) gave no result: its goto was a long slew that was still running when the move was sent.

With the guard (build 0.4.0-32-g5bde87d): after opening the arm, a bare `:MTw01#` `:MTs01#` moved the base 15" to 16" and the arm 15" to 17" (1x, twice). Gotos still slew fast: the base reached 1024x on a 7.5 degree goto, the arm 570x on a 3 degree one; park completed both times.
