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
| D06 | night | Frame quality gate: drop frames trailed from the start (host-tested) and frames with doubled stars | partly done | 2026-12-20 |
| D08 | night, owner | Photometry screen: no daemon handles its nine methods | open | 2026-12-20 |
| D09 | night | Polar alignment: the one-star form and resuming a paused run are not done | partly done | 2026-12-20 |
| D12 | host, owner | Guest mode (8-client cap, guest method table) | open | 2026-12-10 |
| D13 | host, owner | Master claim and release, client identity | open | 2026-12-10 |
| D14 | indoors, owner | Guider limit warning: built, not yet seen or heard on the unit | partly done | 2026-12-09 |
| D16 | owner | Send spec corrections upstream | open | 2026-12-10 |
| D20 | indoors, owner | Network group (pi_station_*, pi_set_ap, ...) stays with stock | open | 2026-12-10 |
| D21 | indoors | Power methods (pi_reboot, pi_shutdown) stay with stock | open | 2026-12-10 |
| D25 | indoors | Bluetooth (air_ble) bypasses the front | open | 2026-12-10 |
| D26 | host | Stock Bluetooth firmware update path under a Freestar boot | open | 2026-12-10 |
| D31 | host | Special stacking modes: comet, star removal, AVI (star trails and the streak picture built) | partly done | 2026-12-11 |
| D40 | host | Telemetry: front traces, guider, front and updater metrics, review minors | partly done | 2026-12-12 |
| D49 | host, day | Spec events we do not send (imager functions, imager plumbing, guider) | open | 2026-12-21 |
| D57 | night, owner | AutoFocus: the app's graph not seen | partly done | 2026-12-15 |
| D58 | host, owner | Initialise before a record-button stack that has a master | open | 2026-12-15 |
| D59 | night, owner | Planet mode; Moon view: zoom, tracking rate, stacking | partly done | 2026-12-16 |
| D61 | day | Scenery picture turns purple or gets a strip on the left | open | 2026-12-16 |
| D64 | host | Goto review minors (the Sun check trusts the clock; the slew's path) | partly done | 2026-12-16 |
| D67 | blocked | A velocity path for an open mount firmware | open | 2026-12-17 |
| D70 | night | EQ mode: no meridian flip under the hand-over | open | 2026-12-20 |
| D71 | night | The guider raises limit alerts only during a manual move | partly done | 2026-12-20 |
| D74 | night, host | Mosaic v1 differs from stock's (events, live canvas, canvas JPG) | partly done | 2026-12-21 |
| D78 | host | Rust review leftovers (minors, tests, unit timing) | open | 2026-12-22 |
| D80 | night | The first slew after a reboot stopped about 6 degrees short: not seen on EQ boots since 2026-12-26, alt-az left to check | partly done | 2026-12-22 |
| D83 | night | Tracking drifts on some fields (seen on M35: up to 20 px per 10 s frame) | open | 2026-12-23 |
| D86 | host, owner | Signed update packages from the prebuilt-image build | open | 2026-12-24 |
| D87 | indoors, owner | Calibration frames: the app's screen, a picture with a flat, the automatic run | partly done | 2026-12-12 |
| D90 | host, indoors | A running plan is lost when the front restarts; its stack now ends itself | partly done | 2026-12-26 |
| D92 | night | A dither step once moved the mount 4.4 degrees in RA (EQ, first step of a stack) | partly done | 2026-12-26 |
| D94 | night, host | Star autofocus gives up on sparse fields: the 5-star minimum or a longer exposure | partly done | 2026-12-27 |
| D99 | host, indoors | A USB-C Ethernet adapter (the app's Interface mode: Ethernet, `typec_mode`) | open | 2026-12-28 |
| D100 | day, night, owner | App checks under the hand-over: zoom, photo and recording in the Moon view, the focus box, the stack sliders | open | 2026-12-29 |
| D102 | indoors | freestar-optics: minor review findings (boot wheel race, cleanup if it dies, restart during darks, backlash on stop) | open | 2026-12-29 |
| D104 | night | The mount once stood still for two minutes after a goto, then tracked (M 97, a view plan) | open | 2026-12-30 |
| D105 | night, owner | A mosaic and a view plan started from the app's own screens (run so far by a test client) | open | 2026-12-31 |
| D106 | indoors, night | Wedge mode: `scope_axis_rate` and the joystick with tracking on (dither and goto correction are fixed) | partly done | 2026-12-31 |
| D107 | indoors, host | Alpaca server: the minor findings of the stage 1 review | open | 2026-12-31 |
| D108 | indoors, night, owner | Alpaca stage 1: Stellarium, ConformU, pulses under stars | open | 2026-12-31 |
| D109 | host, indoors | Alpaca camera: gaps between app stack and plan steps | open | 2026-12-31 |
| D110 | night, indoors | Declination play of about 14 arcmin: small pulses and dithers do nothing | open | 2026-12-31 |
| D113 | night | The app's polar alignment read near zero where N.I.N.A. found a large error | open | 2026-12-31 |

