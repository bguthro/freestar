# freestar-guider

Freestar's open replacement for the stock guider (`zwoair_guider`): the JSON server on **TCP 4400**, the mount driver
for `/dev/ttyS3`, and the serial bridge on **TCP 4030** (raw) and **TCP 4040** (control). Clean room: behavior only
(bytes, texts, order, timing), never ZWO code.

Design: `docs/superpowers/specs/2026-12-08-guider-daemon-design.md`. Evidence: `docs/validation/guider-reference.md`
(OBSERVED on a stock boot), `guider-frame-source.md`, `guider-stock-world-without-guider.md`,
`guider-imager-requests.md`, `guider-gaps-for-seestar-spec.md`. Plans: `docs/superpowers/plans/2026-12-08-guider-daemon-*.md`.

## Status

On the unit since release `0.3.1-94`; the app has run against it (connect, open arm and the joystick at both levels: `docs/validation/app-run.md`; the app's goto: `docs/validation/goto-on-unit.md`),
and the front's goto, view plans and a 75-minute stack ran on it (`docs/validation/night-2026-12-18.md`).

Built, host-tested and **running on the unit** (Freestar boot; results in `docs/validation/guider-on-unit.md`): the 4400 protocol
and server, the mount driver, the getters, goto, park, sync, abort, `scope_move_left_by_angle`, `scope_fine_move`, the stock mount
start-up (time and site), and the serial bridge. The stock imager's dithered stack ran end to end on it (588 good frames over three
hours, no guider restarts). Note that the S50 imager's own dither is `scope_fine_move` plus `scope_sync`: it never sent `guide`,
`dither` or `loop` to the guider, so those are exercised only on the host. The guiding workflow (`src/guiding.rs`,
`src/methods_guiding.rs`) drives a **simulated guide star**, because the stock guider has no real frame input; its control laws
are approximations from behavior. **Not built or not observed:** real guide pulses to the mount (the serial form is unobserved),
the stock `-H` go-home, and the compass heading as a first guess for `:SZ#` (`scope_sync` sets the azimuth from a solved place instead, below).

## What it answers on 4400

`test_connection`, `get_connected`, `get_app_state`, `get_setting`, `set_setting`, `speed_move_ratio`, `scan_am5`
(answers 210), `get_mount_list`, `can_goto`, `get_pixel_scale`, `scope_get_cap`, and the mount getters
`scope_get_equ_coord` (which also sends the `ScopeTrack` event, as stock does), `scope_get_state`, `scope_get_horiz_coord`,
`scope_is_moving`, `scope_get_mode`, `scope_get_track_state`, `scope_get_pierside`, `scope_get_track_mode`,
`scope_get_slew_rate`, and the setters observed in capture B: `scope_abort_slew`, `scope_move`, `scope_set_track_state`,
`scope_park` (with its `ScopeHome` events), `scope_goto` (with `ScopeGoto`/`ScopeTrack` events; `:CE#` before it while the charger is online, else `:CD#`; no `:SZ#`, see `scope_sync`; a goto is complete once `:GU#` has `N` and neither the goto nor the backlash code),
`clear_az_state` (answered 0, nothing to forget here; the app repeats it until answered when it leaves polar alignment), `scope_set_eq_mode`, `scope_set_location`, `scope_get_location`, `scope_get_time`, `scope_set_time`, `scope_sync` (also sets the mount's azimuth, see below),
`scope_set_track_mode` (the mount numbers the rates sidereal, lunar, solar; replies keep stock's list order), `scope_set_slew_rate`, and the beep and guide-rate answers (207 and 210). Added after the first run on the unit: `scope_speed_move` as the app's joystick (`percent`, `level`,
`angle`, `dur_sec`; percent 0 stops), `scope_move_to_horizon` (the app's "open arm", with `ScopeMoveToHorizon` events; once the arm has opened it sets both axes to 1x, so a lost rate command cannot leave the top rate in force (D92: seen on the unit 2026-12-30; an aborted opening is left as it is); it reads the altitude first and
moves nothing if the arm is already open), `pi_set_time`, `set_user_location` and `get_user_location` (the app sends them at every connect),
`scope_get_ra_dec`, `scope_get_axle_coord`, `get_flip_calibration` and `flip_calibration` (a cached false and a no-op that succeeds), and
`scope_set_track_state` in the app's object form `{"tracking": bool}`. Anything else is `103 method not found`, which is also what the stock
32-bit guider says for `flip_calibration` and `get_device_state`. Reply lines are byte-compatible with the stock ones
(member order, `\r\n`); the imager checks some replies by substring.

A `scope_park` sent while the mount is still stopping after `scope_abort_slew` or `scope_move none` answers 203 (the mount would drop it unnoticed).

The mount is touched only when a request needs it; nothing polls the line at rest. While a motion runs, the goto and park watcher reads the status every 500 ms until it ends (a goto ends after the slew and the few seconds of clearing backlash, status digit 6, when the mount tracks by itself; a park sent sooner is ignored by the mount), the move-by-angle worker reads the axis angle (`:GDr#`), and a fine move waits out its duration and then for a status with `N` (seen on the unit: a tracking mount's status does not end in `0`). On a tracking wedge a fine move's x is not a plain `:MT` (the mount does not add one to the RA motor's tracking): it is run as a pulse is, so that the pointing moves as it would with tracking off (x > 0 west); east runs at 0.9x sidereal at most and so takes longer, and the reply still comes after it. With no mount (the device is absent or A park sent after `scope_abort_slew` answers 203 until the mount reports no movement, because it drops a park sent while it is still stopping.
held by another process) a mount request answers 315.

## Equatorial (wedge) mode

The app switches with `scope_park {"equ_mode": true}`; the mode is set once the mount is home, and was seen to take effect indoors. When the mount first answers
after a boot, the guider broadcasts `MountMode`: the stock imager asks the mode once, before the mount can answer, and would keep alt-az
(and show it on the LED).
Run on the unit indoors on a wedge (2026-12-20, `docs/validation/goto-on-unit.md`): the arm open, a goto, the joystick and fine moves, 11 minutes of tracking across the meridian and a park (that keeps EQ). Not on the sky (`docs/validation/night-tests.md`). When a goto ends the guider reads whether the mount is tracking and, if not, asks for it (`:Te#`) as stock does, then reports what the
mount says; after a client's stop it only reports.
Not handled: a meridian flip (`docs/research/deferred.md`), and the mount's limit alerts outside a manual move (the meaning of the status flags is only inferred). The manual-move warning below has not been seen or heard on a unit.

## Limit warnings

While a `scope_speed_move` runs, the guider reads the mount's status, and if the joystick is pushing into a limit it reports (up, down,
left or right) it sends `Alert` 532, 533, 540 or 541 and asks the stock imager (loopback 4701, `play_sound` 24, 25, 42 or 41) for the voice
prompt, again every 3 s while it stays there. The prompt is not asked for when the app's sound setting (`beep_volume`) is `close`,
when "do not disturb" (`dark_mode`) is on, or when the settings cannot be read. This is the only sound the stock guider makes.

## The Sun

With the clock unset (before 2023) `scope_goto` and a starting `scope_axis_rate` are refused with 207, since the Sun cannot be placed. The last four connection slots (of 16) are kept for loopback. `scope_goto` is refused with 207 `too close to the sun` when the target is within 30 degrees of the Sun, whoever asks (the front, the app, a bridge
client), and the mount is not written to (`freestar-sun`; proved on the unit with a raw `scope_goto` at the Sun's position, release 548). The
per-axis rates below are checked with the same test.

## Per-axis rates and a status snapshot (a Freestar capability)

Not stock guider methods (a stock guider answers them 103) and not needed for parity with the stock app: they generalize the
app's joystick (`scope_speed_move`, a timed move) into a rate the guider keeps going, for clients such as an ASCOM Alpaca
`MoveAxis` layer, a satellite tracker or a jog control. Code: `src/axis.rs`; tests: `src/axis_tests.rs`.

| method | params | reply |
|---|---|---|
| `scope_get_axis_rates` | none | `{"axes":[{"min","max"},{"min","max"}],"renew_sec":10}`, degrees per second (1x to 400x sidereal) |
| `scope_axis_rate` | `{"axis":0\|1,"rate":deg/s}` | `0`. Axis 0 is the base, 1 the arm; rate 0 stops that axis only; sending a rate again renews it; a changed rate or direction stops the axis first, because the mount ignores a new rate while a timed move runs; with `"renew":true` it only renews the rate still in force and never starts one (207 once anything has ended it). 204 outside the range; 207 if another connection holds non-zero rates, if another motion runs (`mount is busy: <name>`) or near the Sun (`too close to the sun`); 270 for a downward arm rate at or below the horizon. On a tracking wedge a `:MT` replaces the tracking of axis 0, so the command sent is the one whose motor runs at tracking plus the asked rate (the joystick is left as stock). The mount ignores a timed move longer than 10 s, so a pulse or wedge fine move that runs longer is re-sent in pieces. `scope_fine_move` with `backlash_comp` (the stock imager sends it) uses the mount's backlash move `:MTD`; with no compensation stored in the mount, as on the S50 seen, it moves as `:MT` does |
| `scope_get_status` | none | `{"status"(:GU),"alt","az","ra","dec","rates":[r0,r1],"stopped"}`; `stopped` says why the last rate ended by itself (`lapsed`, `too close to the sun`, `below horizon`, `client closed`, `mount`) |

Mount commands are the ones `scope_fine_move` sends: per axis `:Rvr<x>#` / `:Rvd<x>#` (multiples of sidereal) and a 2 s timed
move `:MT<e|w|n|s>02#`, re-sent every second while the rate holds; `:Qe#` / `:Qn#` stop one axis. Directions follow
`scope_fine_move`: a positive base rate is `e`, a positive arm rate `n`.

Guards:

- **Exclusive with the other motions, both ways.** While a rate runs, `scope_goto`, `scope_park`, `scope_move`,
  `scope_speed_move`, `scope_fine_move`, `scope_move_left_by_angle` and `scope_move_to_horizon` answer 207 (their stop forms,
  `scope_move` `none` and `scope_speed_move` at 0 percent, and `scope_abort_slew` still work and end the rates). A rate does not
  start while a goto, park or move runs (the watcher, the motion lock or the `:GU#` status says so).
- **Never near the Sun.** The pointing is checked with `scope_goto`'s test before a rate starts and before every re-send.
- **Not below the horizon.** At altitude 0 or less: in alt-az a downward arm rate stops and upward is allowed; on a wedge neither axis is
  the altitude, so every rate stops and is refused (a goto or park still moves the mount).
- **The last stop.** When the last rate ends with tracking off, `:Q#` follows the axis stop: after tracking has been on, the axis stop alone leaves
  the mount reporting a move (seen on the unit).
- **A lease.** A rate lapses if its client does not renew it within 10 s, and stops when the client's connection closes (the server
  also closes a silent non-loopback connection after 15 s).
- If the guider itself dies, the mount stops within 2 s: every timed move is 2 s.

Run on a unit 2026-12-17 (release 561): `docs/validation/axis-rates-on-unit.md`.

## Pulse guiding (a Freestar capability)

For an Alpaca client's `PulseGuide`. Code: `src/pulse.rs`; tests: `src/pulse_tests.rs`. Host-tested, and run on a unit under stars through the Alpaca server (`docs/validation/alpaca-on-unit.md`).

| method | params | reply |
|---|---|---|
| `scope_pulse_guide` | `{"direction":"north"\|"south"\|"east"\|"west","ms":1..10000,"rate":0.1..1}` (rate in multiples of sidereal) | `0` at once; 204 outside the ranges, or above 0.9 for east and west in the wedge; 207 not tracking, another motion running, near the Sun or the zenith, clock or site unset |
| `scope_get_pulse_guiding` | none | `{"ra":bool,"dec":bool}` |

A pulse moves the pointing as `ms` at `rate` would; the motor may run at another rate for another time, because the mount does not add a slow
move, or a wedge-mode RA move, to tracking (`docs/validation/pulse-guide-on-unit.md`). Wedge: declination at `rate`; east `e` at `1 - rate`,
west `e` at `2 + rate`. Alt-az: the movement is split between the two motors, each at 2x. RA and Dec pulses run together, a second pulse the
same way adds to the first (up to 99 s of movement in all), and any other motion, stop or tracking change ends a pulse first.

A goto, park, move, abort or rate stops a pulse, one still being checked included (207 `stopped`). After a motor stops, the next pulse waits
200 ms before giving it a rate.

## The serial bridge

4030 passes raw bytes between clients and the mount line; 4040 takes `set_settings` and `disconnect`. **With the default
`admission: "open"`, any client on the network can write to the mount's motor controller.**

`"admission": "signed"` gates 4030 by source address, as stock does. A client first completes the handshake on 4040:
`get_verify_str` returns a random 32-character challenge (`{"str": ...}`), then `verify_client` with `{"sign", "data"}`, where
`data` is that challenge and `sign` is its base64 SHA1withRSA signature. The signature is checked against the RSA public key
in the PEM file named by `public_key` in `guider.json` (`BEGIN PUBLIC KEY` or `BEGIN RSA PUBLIC KEY`; the key is the owner's
to provide, none is shipped). On success the reply is `0` (firmware 9.31 style; the 9.75 encrypted-RPC envelope is not built).
A 4030 client is accepted only while a verified 4040 client from the same address is connected, and is dropped when the last
one goes. A challenge is good for one attempt, a failed attempt clears verification, and without a usable key nobody verifies
(fails closed). Under `open` the two handshake methods answer 103.

`set_settings` stores the settings and answers 0, as stock does, but a changed baud rate is not applied: the daemon sets
the line to 115200 8N1 raw every time it opens `/dev/ttyS3` (the kernel leaves it at 9600 cooked, and nothing else sets it
without ZWO's guider), and a warning is logged once if a client asks for anything else.

## Configuration

`freestar-guider [--listen ADDR:PORT] [--control ADDR:PORT] [--bridge ADDR:PORT] [--config FILE] [--otlp URL] [--metrics ADDR:PORT]`. `--metrics` (127.0.0.1:9480 on the unit, collected by `freestar-system`) serves `freestar_guider_requests_total` by method and reply code. With `--otlp http://HOST:4318` it sends
a trace span for each request (method and reply code only, never a body); without it nothing is sent.

**Start-up.** Like the stock guider, `freestar-guider` configures the mount by itself once it answers: `:GV#` until it
does, `:GP#`, `:GVT#`, `:SH0#`, then the time (local time and the zone offset from the system clock) and, if `guider.json`
has a `"site": {"lat": <deg>, "lon": <deg east>}`, the site. A mount that has not had these answers `:GAT#` with `e7#` and
refuses a goto (found on the unit, 2026-12-08). It retries every 10 s while the mount does not answer. The site lives in the
unit's file only.

`/home/pi/freestar/guider.json` (all members optional): `device` (default `/dev/ttyS3`), `mount_name` (default
`Seestar S50`), `admission` (`open` or `signed`), `public_key` (absolute path of the PEM a `signed` bridge checks against), `site` (`{"lat":..,"lon":..}`, see Start-up), `trace` (`true` logs each 4400 request as `method -> code` to the journal, never parameters; successful status polls are left out, so they do not use up the journal rate limit), `dec_takeup_arcmin` (0 to 30, default 0: none; when a `scope_fine_move`, the dithers' move, takes
declination the other way from the fine move before it, that much extra is run first, at 6x sidereal, about 10 s for 15; any other motion in between and
none is added; host-tested, the right amount not yet measured on the sky, D110). Arguments: `--listen`, `--control`, `--bridge`, `--config`.

## Build and test

`cargo test` (dependencies come from crates.io, pinned by `Cargo.lock`; the pinned toolchain is in `rust-toolchain.toml`). The black-box
test runs the real binary and fuzzes all three listeners, failing on any thread panic. The release profile uses
`panic = "abort"`.

Events: every event line the guider sends is built by a constructor in `daemons/events` (`guiding.rs`), checked on the host against the spec's schemas, and written by `protocol::event_value`. Three text differences from before the move: `MoveByAngle value` is a JSON number rounded to six places (stock prints six fixed decimals, a JSON number has no trailing zeros, so a whole value prints as `5`); `CalibrationDataFlipped` carries `Mount` (the spec requires it); a number below 1e-5 or from 1e16 up prints as JSON does (`3e-6`) where the old code wrote a long decimal. `protocol_tests.rs` pins the text of every guider event.

## `scope_sync` and the mount's azimuth

After a boot the mount's azimuth zero is arbitrary and `:CM#` never fixes it: on 2026-12-21 it was about half a turn off the sky, the mount tracked
the wrong way and every goto missed (`docs/validation/night-2026-12-21.md`). So before its `:Sr`, `:Sd`, `:CM#`, `scope_sync` works out the true azimuth of
the synced place (`freestar_sun::horizontal`, the guider's site and clock) and, if the mount's `:GZ#` differs by 2 degrees or more, sends
`:SZ%03d#` with it (whole degrees, north through east; the mount answers `1`). It does nothing in EQ mode, without a site, with a clock that was never set, while any movement is running (the azimuth in flight is not the sky's),
for a place at or below the horizon (the sync is refused anyway), within 10 degrees of the zenith (altitude 80 or more, where an azimuth is
ill-conditioned), or when the mount's altitude (`:GA#`) is more than 10 degrees from the solved place's (a wrong clock or solve; the altitude zero does not
depend on the azimuth zero). A refused or failed `:SZ` is logged once and the sync goes on. The journal
line (`azimuth set at a sync, the mount was N degrees off`) holds the size of the correction only. The front needs nothing: its whole-sky recovery
already calls `scope_sync`. Host-tested on a fake mount; see `docs/validation/night-2026-12-21.md` for the by-hand proof and what is left to prove on the unit.
