# Deferred work

A running list of things decided "not now". Each entry says what was deferred, when, why, and where it would be picked up.
**Open** work is in the first table. Every open row has a tag for where it can be done, so nobody has to work that out again:

- **`host`**: on the Mac only (code, tests, docs, spikes on saved frames); no scope needed.
- **`indoors`**: needs the scope powered on indoors (no sky; the arm stays closed or moves only with the owner's say-so). Includes a stock boot (`handover.sh off`) to read stock's behavior.
- **`day`**: needs the scope outside in daylight (no stars): scenery and terrestrial work, or the Moon when it is up by day and well away from the Sun.
- **`night`**: needs a clear night outside (stars; solves, stacks, focus on stars, the EQ mount).
- **`owner`**: needs the owner at the app or a decision from them (a recording of the app, a judgement of the picture, an outward-facing step).
- **`blocked`**: waits on something outside the project.

A row has more than one tag when it has more than one part; the first tag is the part that can start soonest. A new deferral is a new line in the Open table
(the next `D` number, its tags, a title of one line, `open`, the date) and its detail under the same id in [`deferred-notes.md`](deferred-notes.md): what was deferred, why, where it is
picked up. When an item is finished, proved or superseded, delete its line and its notes: the evidence belongs in the validation note, README or design it changed,
and the history is in git (`git log -S'## D38' -- docs/research/deferred-notes.md`). An item with some parts done and some open stays as `partly done`, with the done parts marked in its notes.
Ids are never reused: the next one is **D114** (raise it when you take it).

## Open

One short line per item, in `deferred-notes.md` under the same id with the evidence and history. `uv run python -m research.deferred_list --tag indoors` (in `tools/`) lists the open rows that
a tag can start; `--status open`, and `--notes D38` prints one item's notes. Status is `open` or `partly done` (some parts are built or seen; the notes say which).

| id | tags | item | status | since |
|---|---|---|---|---|
| D02 | day, night, owner | Moon button: works on the sky; zoom in the Moon view left | partly done | 2026-12-20 |
| D03 | night | Guider sets the mount's azimuth at a sync (built, seen once; more nights) | partly done | 2026-12-21 |
| D04 | night, owner | Moon button and the compass: out-of-level scope, calibration lost after reboots | open | 2026-12-21 |
| D05 | indoors | Stock imager crashes (the 12-20 crash not reproduced; get_focuser_caps refused) | partly done | 2026-12-20 |
| D06 | night | Frame quality gate: tune the thresholds on the sky | partly done | 2026-12-20 |
| D08 | night, owner | Photometry screen: no daemon handles its nine methods | open | 2026-12-20 |
| D09 | night | Polar alignment: the one-star form and resuming a paused run are not done | partly done | 2026-12-20 |
| D10 | night, owner | Hours-long hand-over runs with stars | partly done | 2026-12-14 |
| D12 | host, owner | Guest mode (8-client cap, guest method table) | open | 2026-12-10 |
| D13 | host, owner | Master claim and release, client identity | open | 2026-12-10 |
| D14 | indoors, owner | Guider limit warning: built, not yet seen or heard on the unit | partly done | 2026-12-09 |
| D15 | night | Plate solver on single live frames (done on the sky; the rest) | partly done | 2026-12-10 |
| D16 | owner | Send spec corrections upstream | open | 2026-12-10 |
| D17 | host | Front slots against a slow-drip peer | open | 2026-12-10 |
| D18 | host | Synthesized Version greeting for outside clients | open | 2026-12-10 |
| D19 | host | Front minors from the build review (triaged; the rest harmless) | partly done | 2026-12-10 |
| D20 | indoors, owner | Network group (pi_station_*, pi_set_ap, ...) stays with stock | open | 2026-12-10 |
| D21 | indoors | Power methods (pi_reboot, pi_shutdown) stay with stock | open | 2026-12-10 |
| D22 | blocked | pi_get_time after 2038 fails on the 32-bit time_t | open | 2026-12-10 |
| D24 | host | Stage 1 review minors (triaged; the blank line is done, none else matter) | open | 2026-12-10 |
| D25 | indoors | Bluetooth (air_ble) bypasses the front | open | 2026-12-10 |
| D26 | host | Stock Bluetooth firmware update path under a Freestar boot | open | 2026-12-10 |
| D27 | host | Blind (no-hint) plate-solve fallback (tetra3 ruled out) | open | 2026-12-11 |
| D28 | indoors | Camera daemon: direct I2C exposure control, the vendor ISP path | partly done | 2026-12-11 |
| D29 | host | Stage 2 review minors (solver harness) | open | 2026-12-11 |
| D30 | host | Stage 2 task-review minors, per module | open | 2026-12-11 |
| D31 | host | Special stacking modes: comet, star removal, AVI (star trails and the streak picture built) | partly done | 2026-12-11 |
| D34 | host, owner | Stock's stacks are not linear on bright stars | open | 2026-12-12 |
| D35 | indoors | Live view gaps (failure shape, modes other than star, ffff images) | open | 2026-12-12 |
| D36 | night, owner | Star-mode camera trace under strace (needs stars) | partly done | 2026-12-11 |
| D37 | night | Live stack gaps (4d) | open | 2026-12-12 |
| D38 | night | Stack dither (works on the sky; what stock syncs to and waits is open) | partly done | 2026-12-22 |
| D39 | indoors, owner | Dark library gaps (4e): the app run and a stacked picture with a flat left | partly done | 2026-12-12 |
| D40 | host | Telemetry beyond metrics | partly done | 2026-12-12 |
| D41 | host, owner | Log export to VictoriaLogs | partly done | 2026-12-12 |
| D42 | host | Whole-sky solver tiles, finer drop reasons, 2 s standalone solves (superseded for tiles) | partly done | 2026-12-13 |
| D43 | host | Epoch of the pointing hint | partly done | 2026-12-13 |
| D46 | host | Blind solve: what diofinder does | open | 2026-12-13 |
| D48 | owner | Stock's two ScopeTrack events at a star-view start | partly done | 2026-12-21 |
| D49 | host, day | Spec events for imager functions we do not have (AutoExp, BatchStack, ...) | open | 2026-12-21 |
| D50 | host | Spec events for imager plumbing (Alert kinds, AppStateChange, ...) | open | 2026-12-21 |
| D51 | host | Spec events for the guider (AppState, MountConnection, ...) | open | 2026-12-21 |
| D52 | owner | The app leaves continuous capture when the hand-over stops the live view | partly done | 2026-12-14 |
| D53 | night | Continuous capture, first cut | partly done | 2026-12-14 |
| D54 | indoors | Recording a pure stock boot | open | 2026-12-15 |
| D55 | owner | The replayer's shape rules are first guesses | open | 2026-12-15 |
| D56 | owner | Replayer: later work (heartbeats done) | partly done | 2026-12-15 |
| D57 | night, owner | AutoFocus events (partly done) | partly done | 2026-12-15 |
| D58 | owner | Initialise before a record-button stack that has a master | open | 2026-12-15 |
| D59 | night, owner | Planet mode and the rest of Moon mode | partly done | 2026-12-16 |
| D61 | day | Scenery picture turns purple or gets a strip on the left | open | 2026-12-16 |
| D63 | night, owner | App walk-through gaps (saturation, brightness, smart track) | open | 2026-12-16 |
| D64 | host | Goto review minors (the Sun check trusts the clock; the slew's path) | partly done | 2026-12-16 |
| D65 | night | View plans: seen on the sky; the open gaps | partly done | 2026-12-17 |
| D66 | night, owner | Mosaic under the hand-over: stock's own panels | open | 2026-12-17 |
| D67 | blocked | A velocity path for an open mount firmware | open | 2026-12-17 |
| D68 | night, owner | The .jpg and _thn.jpg beside a stack; the wheel after a plan | partly done | 2026-12-17 |
| D69 | night, owner | Stock mosaics are not paneled (spec corrected) | partly done | 2026-12-17 |
| D70 | night | EQ mode: no meridian flip under the hand-over | open | 2026-12-20 |
| D71 | night | The guider raises no limit alerts | open | 2026-12-20 |
| D73 | owner | Busy and conflict answers that differ from stock's | partly done | 2026-12-21 |
| D74 | night, host | Mosaic v1 differs from stock's (events, estimated hours, live canvas, EQ) | partly done | 2026-12-21 |
| D76 | host | Mosaic: tile backgrounds beyond a constant (the heater stays off per boot, decided) | partly done | 2026-12-22 |
| D78 | host | Rust review leftovers (minors, tests, unit timing) | open | 2026-12-22 |
| D80 | night | The first slew after a reboot stops about 6 degrees short (the solve recovers it) | partly done | 2026-12-22 |
| D83 | night | Tracking drifts on some fields (seen on M35: up to 20 px per 10 s frame) | open | 2026-12-23 |
| D86 | host, owner | Signed update packages from the prebuilt-image build | open | 2026-12-24 |
| D87 | indoors, owner | Calibration frames: the automatic run as a wheel sequence | partly done | 2026-12-24 |
| D90 | host, indoors | A stack outlives the front's plan: the stack daemon is given an end time and stops itself | partly done | 2026-12-26 |
| D92 | night | A dither step once moved the mount 4.4 degrees in RA (EQ, first step of a stack) | partly done | 2026-12-26 |
| D94 | night, host | Star autofocus gives up on sparse fields (NGC 2903, M 97) | open | 2026-12-27 |
| D99 | host, indoors | A USB-C Ethernet adapter (the app's Interface mode: Ethernet, `typec_mode`) | open | 2026-12-28 |
| D100 | day, night, owner | App checks under the hand-over: photo, recording and zoom on the newer video path, the focus box, the stack sliders | open | 2026-12-29 |
| D102 | indoors | freestar-optics: minor review findings (boot wheel race, cleanup if it dies, restart during darks, backlash on stop) | open | 2026-12-29 |
| D103 | night, owner | Mark labels on the live stacking screen: built, not yet seen on a solved stack | partly done | 2026-12-30 |
| D104 | night | The mount once stood still for two minutes after a goto, then tracked (M 97, a view plan) | open | 2026-12-30 |
| D105 | night, owner | A mosaic and a view plan started from the app's own screens (run so far by a test client) | open | 2026-12-31 |
| D106 | indoors, night | Wedge mode: our fine moves (dither, goto correction) do not move the tracking axis as asked | partly done | 2026-12-31 |
| D107 | indoors, host | Alpaca server: the minor findings of the stage 1 review | open | 2026-12-31 |
| D108 | indoors, night, owner | Alpaca stage 1: Stellarium, ConformU, pulses under stars | open | 2026-12-31 |
| D109 | host, indoors | Alpaca camera: gaps between app stack and plan steps | open | 2026-12-31 |
| D110 | night, indoors | Declination play of about 10 arcmin: small pulses and dithers do nothing | open | 2026-12-31 |
| D111 | indoors, night | Alpaca `MoveAxis` direction on the RA axis may be reversed for N.I.N.A. | partly done | 2026-12-31 |
| D112 | night | PINS autofocus fails when a frame has no stars (a PINS bug; step 10 works around it) | partly done | 2026-12-31 |
| D113 | night | The app's polar alignment read near zero where N.I.N.A. found a large error | open | 2026-12-31 |

