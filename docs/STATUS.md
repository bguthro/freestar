# Project status

Where Freestar stands, on one page. **Last updated: 2027-01-02.** Each commit that moves a stage updates it; detail lives in the linked
documents. What the maintainer's own scope runs is on [`unit-status.md`](unit-status.md).

## What Freestar is

An open OS for the ZWO Seestar S50 (Rockchip RV1126). It boots beside the stock system, can be switched back at any time, and replaces
ZWO's closed userland piece by piece, behind a front that keeps the phone app working. It has run on the maintainer's scope and on a
contributor's. Design: [`superpowers/specs/2026-11-13-freestar-design.md`](superpowers/specs/2026-11-13-freestar-design.md).

## What you can do with it today

- **Use the phone app** as before. With the camera hand-over on, Freestar's own daemons take the pictures; it is off by default
  (`/usr/lib/freestar/handover.sh on`), and switching it off returns stock and its camera.
- **Observe:** live view, goto with plate-solve centering, live stacking with a quality gate and calibration frames, star autofocus,
  view plans, mosaics and polar alignment on a wedge.
- **Use other software** over Alpaca (N.I.N.A. has run on the sky; Stellarium has slewed the scope indoors).
- **Install, update and go back:** signed updates with rollback, and a fall back to stock.

Experimental: proven on very few scopes, and most features on only a night or two. Make a [backup](guides/backup.md) first.

## Where each part stands

"On the sky" means seen working under stars; "on the unit" means seen on a scope, not under stars.

| Part | State | Read more |
|---|---|---|
| Backup, restore, USB recovery | done, rehearsed | [guide](guides/backup.md), [validation](validation/backup-recovery-validation.md) |
| Boot, root image, signed updates, rollback | done, on the unit | [validation](validation/updates.md), [`os/`](../os/README.md) |
| Open kernel drivers (sensor, capture, focuser, beeper, LEDs, compass) | on the unit; the camera stack must not be unloaded at runtime | [validation](validation/open-drivers.md) |
| Front (4700), system methods, album and files, discovery | done; system methods narrower than planned (network and power stay with stock); guest mode and the master client on 4700 (not yet tried from the app) | [`daemons/`](../daemons/README.md) |
| Plate solving and annotation, including the Mark labels | done, matched against stock on saved frames | [solver](validation/solver-on-unit.md), [annotation](validation/annotate-on-unit.md) |
| Camera and live view | on the sky; dark frames match stock; scenery and Moon are hardware-encoded video | [camera](validation/camera-on-unit.md), [encoder](validation/hardware-encoder-on-unit.md) |
| Live stacking and saved files | on the sky, long runs without drops | [night](validation/night-2026-12-18.md), [replay](validation/replay-on-unit.md) |
| Dark, bias, flat and hot-pixel calibration | on the unit; not yet run from the app, no stacked picture with a flat yet | [validation](validation/calib-frames-on-unit.md) |
| Goto, view plans, mosaics | on the sky, started by a test client; a mosaic and a plan from the app's own screens not yet | [view plans](validation/view-plan-on-unit.md) |
| Autofocus, filter wheel, focuser | on the unit and (autofocus) on the sky; sparse star fields can defeat autofocus | [optics](validation/optics-on-unit.md) |
| Polar alignment | on the sky; the app's knob directions confirmed; one night's figure disagreed with another method | [validation](validation/polar-align-on-unit.md) |
| Guider: mount, per-axis rates, pulse guiding | on the sky | [guider](../daemons/guider/README.md), [rates](validation/axis-rates-on-unit.md), [pulses](validation/pulse-guide-on-unit.md) |
| Stack dithering | on by default, following the app's `stack_dither` setting; step size measured on the sky; declination play swallows much of that axis; steps are now checked against the stars and pushed further while the sky stays (host-tested, needs a clear night) | [design](superpowers/specs/2026-12-22-stack-dither-design.md) |
| Alpaca server (replaces ZWO's): telescope, camera, focuser, wheel, dew heater | on the sky with N.I.N.A.; passes ConformU without errors and slews from Stellarium indoors | [validation](validation/alpaca-on-unit.md), [`alpaca/`](../daemons/alpaca/README.md) |
| Recording and video streams | scenery on the unit; AVI and planet recording not built | [encoder](validation/hardware-encoder-on-unit.md) |
| USB-C Ethernet adapter (the app's Interface mode) | on the unit: the app's switch and a reboot, with an adapter the unit powers | [validation](validation/usb-ethernet.md) |
| Battery and charger status, metrics, traces | done, on the unit | [power](validation/power-status-on-unit.md), [telemetry](validation/telemetry-on-unit.md) |
| Stock's Bluetooth, ISP, GPU and Wi-Fi vendor modules | not started; separate and very large | [roadmap](research/imager-roadmap.md) |

The five imaging stages of the [roadmap](research/imager-roadmap.md) before that last row are closed (the last on 2026-12-31). What they
left out is in the deferred list.

## What is open

Everything decided "not now" is in [`research/deferred.md`](research/deferred.md), one row each, tagged by where it can be done
([details](research/deferred-notes.md)). The larger ones:

- **Not built:** photometry (the app's star-mode screen), star-removal stacking, comet stacking in the live stack (saved frames only, `freestar-stack --comet`), AVI,
  a meridian flip. The methods Freestar does not answer go to the stock imager.
- **Needs a clear night:** dithering, declination play, tracking drift on some fields, the gaps between our mosaics and stock's.
- **Needs the phone app:** a mosaic and a plan from its screens, its stack sliders, zoom, photo and recording in the Moon view.
- **Known differences from stock:** stock's bright stars still peak higher than ours; Bluetooth goes around the front.

## Events

Every event our daemons send is built by one named function in `daemons/events` and checked on the host against the spec's schemas; a
registry there places each of the spec's events, and tests fail if one has no row. Design:
[`superpowers/specs/2026-12-21-event-system-design.md`](superpowers/specs/2026-12-21-event-system-design.md).

## Releases

A [prebuilt pre-release](https://github.com/bguthro/freestar/releases) can be installed without Docker (see the
[README](../README.md#try-a-prebuilt-build)); it may be well behind `main`. Otherwise build your own ([`os/README.md`](../os/README.md)),
which also lets you sign your own updates.

## Debug tooling

A session recorder (debug only): `handover.sh record on|off` writes the decrypted app session, bodies included, to a private file on the
unit; `tools/validation/app_replay.py` replays it and compares replies and events by shape.
[Design](superpowers/specs/2026-12-15-app-session-recorder-design.md).

## Standing rules

Clean room (no ZWO code, binaries or captures in the repo); the observing site is private and never recorded; no slews toward the Sun;
Freestar daemons run only under a Freestar boot. Hardware tests on the maintainer's scope are run by an agent under their permission.
