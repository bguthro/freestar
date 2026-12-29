# Night tests to run

Tests that need the scope outside under a clear night sky. Each says why it matters, how to run it and what it should answer. Mark a
test done by moving it to "Done" with the date and the document that holds the result.

## Ground rules for every night test

- The owner is present and agrees to the session; mount motion only on the owner's go-ahead, never toward or near the Sun.
- Never use the Seestar app (it forces a firmware upgrade).
- The owner's site stays private: no coordinates in the repo, logs or commit messages.
- Talk to 4700 as a verified client: `get_verify_str`, `verify_client` signed with the compatibility key (`~/dev/seestar_private_key.pem`,
  never committed), then every request encrypted as `rpc1:` lines (seestar_alp `device/rpc_crypto.py`). Unverified requests are ignored.
- Attaching strace to `zwoair_imager` kills its magnetometer thread. After any trace, restart the imager (`kill -TERM` its pid; the
  supervisor relaunches it) and check that `sendSensorData` lines are back in the imager log.
- strace: Debian trixie armhf build (libc only), copied to `/tmp` on the unit and removed afterwards; at most 60 s attached; raw output
  stays in the session scratchpad, never in the repo.

## 1. Star-mode camera trace

**Partly done 2026-12-13, indoors** (arm and wheel closed, no stars; see `imager-camera-path.md`, last section): fd 16 is `video1`, 3 buffers, controls on the sensor subdev, view cadence, one frame per stream cycle for 10 s sub-frames. Still open, and needs stars: a running stack (the indoor stack stayed in `Initialise`), the private `'V'` 0xc6 payload, and how the frame period is set for a long exposure.

Why: the live-view trace (`docs/validation/imager-camera-path.md`, Trace window) covered scenery mode with auto-exposure. Stacking uses
star mode with manual exposure, which is the path a replacement imager must reproduce.

How: point at a star field the owner picks, start star view (`iscope_start_view {"mode":"star"}` with no target, so no goto), then a short
stack (`iscope_start_stack`), all inside one 60 s strace window with the same filter as the live-view run
(`-f -tt -s 32 -e trace=ioctl,openat,mmap,read,write,close`). Stop the stack and the view, detach, restart the imager.

Answers: whether exposure and gain are set as manual V4L2 controls and with what values for a 10 s frame; whether raw frames are taken from
`video0` directly (ISP bypassed) or through the ISP; the frame interval and `VBLANK` used for long exposures; which node fd 16 is (opened
at start-up; read `/proc/<pid>/fd/16` while the view runs); the payloads of the private module ioctls (`'V'` 0xc6, 0xc8, 0xc9).

## 2. Plate solver on single live frames

Why: olive-solve (Rust tetra3) solved two deep stacks of a dense Milky Way field within 2 arcsec, about 20 ms per solve on the unit
(`docs/research/imager-reuse.md`, Outside projects). Real use solves single short frames, often in sparse fields.

How: save single sub-frames (2 s and 10 s) from the 4801 image socket or the album, at least one in the Milky Way and one at high
galactic latitude. Build a regional Gaia DR3 database (G < 12, 10 degree radius, fields 0.6 to 1.4 degrees) for each field and solve with
the field width as the estimate (0.71 degrees for the portrait frame). Compare against astrometry.net's solve (the stock imager's) of the
same frame. Time the solve on the unit.

Answers: success rate and error on single frames; the faintest catalog limit needed in a sparse field; seeded (`attitude_hint` from the
mount) versus blind timing; a tile size and database budget for a whole-sky set of regional databases.

Partly answered 2026-12-11 from the saved frames (`docs/validation/solver-on-unit.md`): single 10 s frames in sparse, high-latitude
fields solve at 99.2 % of astrometry.net's rate, median error about 1″, with G < 12 tiles of 8.5° radius. Still open: a dense Milky Way
field, 2 s frames, and seeded versus blind timing.

## 3. The 4800 image header words, on a star field

Why: the 80-byte header of a 4800 image message has six bytes (24 to 29) whose meaning is not known: `03e8`, `0001`, then a word that was
`ffff` in a dark room and `00ac`, `00ad` or `00af` in other frames (`docs/validation/image-socket-4800.md`). Freestar sends the constants;
the stock app may use them. Reading stock's own values under changed conditions settles what they carry without running the app.

How: with the stock world running, connect a plain client to the imager's 4800 on loopback (no trace, no module work), send
`begin_streaming`, and read only the headers (drop the payloads). Start a star view (`iscope_start_view {"mode":"star"}`, no goto) on a star
field the owner picks, and for each condition read about 10 headers: (a) the default exposure and gain; (b) the exposure changed
(`set_setting` or the app-equivalent method for the view exposure, one or two other values); (c) the gain changed (a low, the default and a
high value); (d) stars in the field against the scope capped or pointed at a dark patch; (e) the wheel at IRCUT, at the light-pollution filter
and closed. Record each condition's words and the frames' mean and star count (from `freestar-solve` on a saved frame, or the payload itself).
Also log the requests the stock imager receives on 4700 while the view runs (its own log, if it has one) so the methods the app sends for a
live view are known.

Answers: what `03e8` and `0001` follow (exposure, gain, filter, view mode), and whether the third word is a count of stars, a focus or
brightness measure, or a sequence number. Then Freestar can fill them properly, and the app run at the switch-over has one fewer unknown.
Safe to run first on the night: it only reads.

## Night-run helper

`tools/validation/night_run.py` (standard library only; `scp` it to the unit and run it there) holds the two repeatable pieces:
`headers LABEL [N]` reads N image headers from stock's 4800 for test 3 (read-only), and `stack EXPOSURE_MS FRAMES [RA,DEC|identity]` drives
`freestar-stackd` until FRAMES are stacked, then stops it. `stack` was dry-run indoors on the unit on 2026-12-12 (5 frames at 2 s,
identity registration, stock restored). `headers` has not yet run against live frames: it needs a star view, so its first run is on the sky.
Run order for a night: test 3 with stock up, then a stock 10 s stack as the reference, then stop stock and use `stack` with the mount
RA/Dec as the hint (and once more blind) with `--metrics` and `--otlp` on the daemons; restore stock after each phase.

## Camera hand-over on stars

With `handover.sh on`: `app_session.py --steps connect,status,view,stack,events` on a star field (a real stack, the `Stack` events, `get_view_state` merged state), then auto-focus through the front (`start_auto_focuse`). Indoor part: `handover-on-unit.md`.

## The app's goto under the hand-over

Needs solver tiles for the target (`deferred.md`). See whether the goto centers (within 0.1 degrees), whether 0.5 s star-view frames
solve, and what the app shows during and at the end of it (stock's ends were not recorded, `goto-stock.md`).

## EQ mode on a wedge, under Freestar

DONE 2026-12-20 indoors, release 676 (`goto-on-unit.md`, "EQ mode on a wedge"): items 1 to 4 below, and 11 minutes of tracking across the
meridian. 2026-12-26 on the sky (`eq-night-2026-12-26.md`): gotos, a stack and tracking through the meridian work; the alignment was
about 0.7 degrees out in azimuth. Still to do: stars staying put with the wedge well aligned, tracking well past the meridian, and item 5.

Owner present for every first movement; keep gotos and stacks clear of the meridian
(no flip is handled, `deferred.md`). Record status strings and times, never coordinates.

1. Switch to EQ from the app (arm closed), then open the arm: does it stop with the arm clear of the wedge and tripod? Watch with a hand
   on the stop. Read the altitude the mount reports (`scope_get_state`): is it the sky altitude?
2. A goto to a target away from the meridian: note the `:GU#` status at arrival (`n` or `N`), whether `:Te#` was needed, and that the
   `ScopeTrack` event is right. Stars stay put over a few minutes.
3. The joystick and fine move in both axes; stop a goto part way and check the mount stays stopped.
4. Park, noting how long it takes (our watcher gives up after 120 s; stock's has no limit), and confirm the mode is still EQ.
5. A stack, then the other pending checks (`unit-status.md`). Log the status letters when nearing the meridian, and stop before it.

## The app's polar alignment, under Freestar (D09)

Run once on the sky on a contributor's unit (2026-12-28, `polar-align-on-unit.md`); the figure's direction is still unconfirmed, and it has not solved on the owner's unit. Scope on the wedge, EQ mode on, hand-over on. Start Polar Align from the app and see: the
arm opens, the goto ends near the zenith with tracking off, two turns east across the meridian, then the error figures. Turn one knob a
little: does its figure change the way the app's arrow says (the sign is the likeliest fault)? Then re-check, cancel and restart. If the
wedge has not moved since the recording, the first figure should be near stock's last one. Record stages and states, never coordinates.

## View plans and mosaic, recorded through the app (hand-over off, `handover.sh record on`)

Run a real two-item plan (windows opening within minutes, 60 s each, one item with the LP filter) and a small 2 x 2 mosaic from the app.
Keep from the recording only method names, event names and states. Needed: the stack stage events inside a plan; the `Target` and
`ViewPlan` completion states (ours are guesses: `Target complete`, `ViewPlan complete`); what stock does for a window still in the
future; and the whole mosaic panel sequence (its request carries only angle, scale and map angle) for the mosaic design.
Then with the hand-over on: the same plan under Freestar, checking the stack takes frames, the LP filter and wheel steps per item,
that it stops at dawn, and that it parks at the end with `viewplan_gohome`.

## Done

- 2026-12-18, the autonomous night (`night-2026-12-18.md`): test 3 (header words by wheel position: no dependence), the 2 s goto solve and the whole-sky recovery under the hand-over, a live stack through the front (12 frames, then a 75-minute soak: 458 of 459 frames), star auto-focus (dense field proved, sparse field fails as stock does), a two-item view plan under Freestar (both targets, `ViewPlan complete`, parked), a mosaic start under Freestar (14 min), the stock mosaic (25 min, no panel step) and the Moon's RTSP video. Not done: the strace window (judged unneeded), a stock view-plan recording (stock answered 207 to `set_view_plan` twice), Moon exposure on a real disc, everything needing the app.

- 2026-12-17, the first clear night under the hand-over: tracking and goto, live stack, auto-focus, a two-item plan, the header words (a frame counter), stock's Moon and mosaic starts. `docs/validation/night-2026-12-17.md`. The strace trace was run later the same night in an owner-approved window (`imager-camera-path.md`, fourth run). Still open: mosaic panels, the planet view, the `'V'` 0xc6 payload.

- Test 3, the header words, partly: read on sky 2026-12-12; `03e8 0001` constant, the last word looks like a frame index (`ffff` on alternate frames). The word kept counting across wheel positions, so it does not depend on the wheel. Only the app run is open. Details in `docs/validation/sky-night-2026-12-13.md`.
- Test 2, dense Milky Way field and a sparser one: 61 single 10 s frames solved 61 of 61, median RMS under 1 arcsec, 15 ms per solve, 2026-12-11. Details in `docs/validation/sky-night-2026-12-11.md`. Still open from test 2: 2 s frames from the stock path, and seeded versus blind timing.

## Recording stock's polar alignment (before part 2 of phase 4h)

The recording is private and stays on the unit: it holds the site. Plan: `superpowers/plans/2026-12-23-polar-alignment-part1.md`.

1. Hand-over off, `handover.sh record on`, the scope on the wedge, EQ mode switched from the app.
2. Start alignment with the telescope pointing well to the north or south, not near due east or west at any height. Follow it to the end once.
3. Again, with one deliberate knob turn during the adjustment, so the update is seen.
4. Try pause, cancel and restart. Visit every alignment and calibration screen in EQ mode and note what it offers (a one-star choice?).
5. If it can be done without risk, cover the front for one point, to see how stock reports a retry.
6. Note stock's final error figure and leave the wedge untouched. `record off`. Then hand-over on for the EQ checks above.
