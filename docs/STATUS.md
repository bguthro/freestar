# Project status

A high-level synopsis of where Freestar stands. **Last updated: 2026-12-31.** It is kept current as work lands: each commit that moves a stage updates it. Detail lives in the linked documents; this is the map. What the maintainer's own scope runs is on [`unit-status.md`](unit-status.md).

## What Freestar is

An open OS for the ZWO Seestar S50 (Rockchip RV1126). It boots beside the stock system, can be switched back at any time, and replaces
ZWO's closed userland piece by piece, behind a front that keeps the phone app working. It has run on the maintainer's scope and on a contributor's.
Design: [`docs/superpowers/specs/2026-11-13-freestar-design.md`](superpowers/specs/2026-11-13-freestar-design.md).

## Where each part stands

| Part | State | Where to read more |
|---|---|---|
| Backup, restore, USB recovery | done, rehearsed | [`guides/backup.md`](guides/backup.md), [`validation/backup-recovery-validation.md`](validation/backup-recovery-validation.md) |
| Boot, root image, signed updates, rollback | done, on the unit | [`validation/updates.md`](validation/updates.md), [`../os/README.md`](../os/README.md) |
| Open kernel drivers (sensor, capture, focuser, beeper, LEDs, compass) | built and run on the unit; camera stack must not be unloaded at runtime | [`validation/open-drivers.md`](validation/open-drivers.md) |
| Stage 0: front (4700 pass-through) | done | [`research/imager-roadmap.md`](research/imager-roadmap.md) |
| Stage 1: system methods (network, time, settings, lists, plans) | done, narrower than planned | [`validation/front-on-unit.md`](validation/front-on-unit.md) |
| Stage 2: plate solving and annotation | done, matched against stock on saved frames | [`validation/solver-on-unit.md`](validation/solver-on-unit.md) |
| Stage 3: camera capture | done, dark frames match stock after the black-level fix | [`validation/camera-on-unit.md`](validation/camera-on-unit.md) |
| Per-axis rates and a status snapshot on 4400 (`scope_axis_rate`, `scope_get_axis_rates`, `scope_get_status`; a new capability, not stock parity) | done, proven on the unit; uses the stock mount commands only; refuses beside a goto, park or other move; Sun and horizon guards, a 10 s lease | [`../daemons/guider/README.md`](../daemons/guider/README.md), [`validation/axis-rates-on-unit.md`](validation/axis-rates-on-unit.md) |
| Album and thumbnails (4801) | done | [`validation/image-filer-reference.md`](validation/image-filer-reference.md) |
| **Stage 4: imaging** | **done, closed 2026-12-29**, below; what it left is in the deferred list | [`superpowers/plans/2026-12-11-imaging-stage4.md`](superpowers/plans/2026-12-11-imaging-stage4.md) |
| Telemetry (Prometheus metrics and OTLP traces) | done, proven on the unit | [`validation/telemetry-on-unit.md`](validation/telemetry-on-unit.md), [`../daemons/telemetry/README.md`](../daemons/telemetry/README.md) |
| Power status (battery and charger) | done, proven on the unit: stock reports the real battery, charger state and temperature; gauges on one metrics port (9479); an opt-in low-battery park (`freestar-system --park-below`, off by default), proven with a faked gauge. Open: the kernel status file can lag the charger chip | [`validation/power-status-on-unit.md`](validation/power-status-on-unit.md) |
| **Stage 5: focus, filter wheel, polar alignment, mosaic, scheduler** | **done, closed 2026-12-31**; what it left is in the deferred list. View plans built and run through a night on the sky; star auto-focus run on the sky; the filter wheel and focuser have a daemon of our own under the hand-over (built and host-tested; the app controls and homing seen on a unit; a star autofocus, the wheel closing with the camera idle and a dark run seen); a mosaic is a plan of its centers joined into one picture (seen on the sky 2026-12-30, started through the front; stock's own mosaic is a planned path on a rotated canvas, not panels); polar alignment run on the sky (4h below) | [`validation/view-plan-on-unit.md`](validation/view-plan-on-unit.md), [`validation/night-2026-12-18.md`](validation/night-2026-12-18.md) |
| Own Alpaca server (`freestar-alpaca`; ZWO's is replaced under the hand-over) | stage 1 (telescope and pulse guiding for Stellarium and dithering) built and run indoors on a unit; not yet run with Stellarium, ConformU or under the sky; stage 2 (camera, focuser, filter wheel, dew heater switch, for N.I.N.A.) run on a unit; N.I.N.A. (PINS) captured, solved, centered and polar aligned on the sky; declination play limits small corrections | [`superpowers/specs/2026-12-31-alpaca-design.md`](superpowers/specs/2026-12-31-alpaca-design.md), [`validation/alpaca-on-unit.md`](validation/alpaca-on-unit.md) |
| Stage 6: Bluetooth, ISP/GPU/Wi-Fi vendor modules | not started; separate, very large | [`research/imager-roadmap.md`](research/imager-roadmap.md) |

### Stage 4 phases

| Phase | State |
|---|---|
| 4a stacking library and `freestar-stack` | done; stacks stock's saved frames to within about 0.9 of stock's star signal-to-noise ([`validation/stack-on-unit.md`](validation/stack-on-unit.md)) |
| 4b camera owner (`freestar-camerad`) | done, proven on the unit |
| 4c live view (`freestar-viewd`, the 4800 frame protocol and the video stream) | done, the app has run it; the scenery and Moon views are hardware-encoded 1080 x 1920 video ([`validation/hardware-encoder-on-unit.md`](validation/hardware-encoder-on-unit.md)); the Moon view has held a real disc (centered by hand in the app); the Moon button (the front computes the Moon, slews and centers the disc) has done so on the real sky ([`validation/night-2026-12-22.md`](validation/night-2026-12-22.md)) |
| 4d live stack (`freestar-stackd`) | done, proven on the sky: a 75-minute stack through the front with no drops ([`validation/night-2026-12-18.md`](validation/night-2026-12-18.md)); a field with no solver tile is solved with stock's astrometry.net. Its stars are sharpened to about stock's width. The plate solution in the stack header, the `.jpg` beside a stack, a unit with no solver tiles and the rejection of trailed frames were seen with saved sky frames replayed on the unit ([`validation/replay-on-unit.md`](validation/replay-on-unit.md)). A frame quality gate (poor frames kept out of the stack; the app's save flags decide whether they are kept in the album) is proven on the sky with a defocused field; its trailing threshold only on smeared copies of real frames |
| 4e dark library, single exposures, bias and flat frames | darks and single exposures built, proven on the unit; bias and flat frames (made, applied in the stack, the four calibration-frame methods) built; made and loaded by a stack on a unit, with stock's own `get_calib_frame` answer seen ([`validation/calib-frames-on-unit.md`](validation/calib-frames-on-unit.md)); run through the front but not yet from the app, and no stacked picture with a flat yet; the hot-pixel map built, made on a unit and seen filling pixels in a replayed stack |
| 4f recording and streams | the scenery view streams over RTSP and records mp4, seen on the unit; AVI and planet recording are left out |
| 4g auto-focus | done, run on the sky in a star-rich field ([`validation/night-2026-12-18.md`](validation/night-2026-12-18.md)); a focus in a sparse patch completed ([`validation/night-2026-12-20.md`](validation/night-2026-12-20.md)) |
| 4h polar alignment | wired to the app from a recording of a stock alignment and tested on the host; run once on the sky on a contributor's unit, where the error came down as the knobs were turned ([`validation/polar-align-on-unit.md`](validation/polar-align-on-unit.md)); each figure moves the way the app's arrow says (2026-12-30) ([`design`](superpowers/specs/2026-12-23-polar-alignment-design.md)) |
| 4i goto centering and runs | goto centering proven on the sky, including recovery from a pointing 6 hours wrong; a view plan and a mosaic start ran on the sky |
| 4z switch-over | **done, closed 2026-12-28**: the front answers the camera methods from the stack and view daemons while stock runs without the camera; the app has run it, and a reboot and a daemon crash were survived ([`validation/handover-on-unit.md`](validation/handover-on-unit.md), [`validation/app-run.md`](validation/app-run.md)), and switching it off returns stock with its camera, also for a 25-minute stock mosaic on the sky ([`validation/night-2026-12-18.md`](validation/night-2026-12-18.md)). Off by default (`/usr/lib/freestar/handover.sh on`) |

Phases 4b to 4i reach a user only with the hand-over (4z) on.

## Events

Every event our daemons send is built by one named function in `daemons/events` and checked on the host against the spec's schemas; a registry
there places each of the spec's 111 events (ours, stock's relayed, not applicable, or still to build), and tests fail if the spec has an event
with no row or a daemon builds one by hand. The `to-build` events are in [`research/deferred.md`](research/deferred.md). Design:
[`superpowers/specs/2026-12-21-event-system-design.md`](superpowers/specs/2026-12-21-event-system-design.md); seen on the unit:
[`validation/event-system-on-unit.md`](validation/event-system-on-unit.md).

## Releases

There are no published releases yet: you build the image yourself ([`../os/README.md`](../os/README.md)). The state of the maintainer's own
scope (which build it runs, what has been seen on it, what is still to be checked) is on its own page, [`unit-status.md`](unit-status.md).

## Debug tooling

Session recorder (debug only; designed and built 2026-12-15, used in an app run, [`validation/app-run.md`](validation/app-run.md)): `handover.sh record on|off` makes the front write the decrypted app session, bodies included, to a private file on the unit; `tools/validation/app_replay.py` replays a recording against a front and diffs replies and events by shape. Design: [`superpowers/specs/2026-12-15-app-session-recorder-design.md`](superpowers/specs/2026-12-15-app-session-recorder-design.md), plan: [`superpowers/plans/2026-12-15-app-session-recorder.md`](superpowers/plans/2026-12-15-app-session-recorder.md).

## Deferred items

Everything decided "not now" is in **[`research/deferred.md`](research/deferred.md)**, one row each with the date, the reason and where it gets
picked up. The ones that matter most now:

- Photometry (the app's star-mode screen): deferred, not built; its methods go to the stock imager.
- Left by stage 4: calibration frames from the app and a stack with a flat (D39, D87), app checks on the newer video path (D100).
- Guest mode, master/client identity and the `Client` events.
- Bias, flats and calibration-frame methods; special stacking modes and AVI recording.
- Stock's bright stars still peak higher than ours, after sharpening.
- Bluetooth bypasses the front.

## What is blocked on what

- **A wedge and a clear night:** EQ mode on the sky. Gotos, a stack and tracking through the meridian ran on 2026-12-26 (`validation/eq-night-2026-12-26.md`); left: stars staying put with the wedge well aligned, a stack well past the meridian, and one unexplained 4.4 degree dither step (D92).
- **The app and a clear night:** the stacked picture's sliders (the picture itself was seen in the app 2026-12-24), photo, recording and zoom on the newer video path, the focus box, smart track, goto and mosaic.
- **Recordings of stock:** mosaic panel steps, the Moon and planet modes, and the private camera call ([`validation/night-tests.md`](validation/night-tests.md)).

## Standing rules

Clean room (no ZWO code, binaries or captures in the repo); the observing site is private and never recorded; no slews toward the
Sun; Freestar daemons run only under a Freestar boot. Hardware tests on the scope are done by the maintainer's agent under standing permission.
