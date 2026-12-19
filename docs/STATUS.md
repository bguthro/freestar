# Project status

A high-level synopsis of where Freestar stands. **Last updated: 2026-12-19.** It is kept current as work lands: each commit that moves a stage updates it. Detail lives in the linked documents; this is the map. What the maintainer's own scope runs is on [`unit-status.md`](unit-status.md).

## What Freestar is

An open OS for the ZWO Seestar S50 (Rockchip RV1126). It boots beside the stock system, can be switched back at any time, and replaces
ZWO's closed userland piece by piece, behind a front that keeps the phone app working. Only one scope (the maintainer's) has run it.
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
| Per-axis rates and a status snapshot on 4400 (`scope_axis_rate`, `scope_get_axis_rates`, `scope_get_status`; a new capability, not stock parity) | built and host-tested 2026-12-17 on the stock mount commands only; refuses beside a goto, park or other move and is refused by them; Sun and horizon guards, a 10 s lease; proved on the unit 2026-12-17 (release 561) | [`../daemons/guider/README.md`](../daemons/guider/README.md), [`validation/axis-rates-on-unit.md`](validation/axis-rates-on-unit.md) |
| Album and thumbnails (4801) | done | [`validation/image-filer-reference.md`](validation/image-filer-reference.md) |
| **Stage 4: imaging** | in progress, below | [`superpowers/plans/2026-12-11-imaging-stage4.md`](superpowers/plans/2026-12-11-imaging-stage4.md) |
| Telemetry (metrics and traces for the owner's Grafana and Tempo) | done: proven on the unit 2026-12-12 (metrics scraped by the owner's Prometheus, frame traces in the owner's Tempo) | [`validation/telemetry-on-unit.md`](validation/telemetry-on-unit.md), [`telemetry/README.md`](telemetry/README.md) | [`superpowers/plans/2026-12-12-telemetry.md`](superpowers/plans/2026-12-12-telemetry.md) |
| Power status (charger temperature in the kernel driver) | done and proven on the unit 2026-12-13 (release 0.3.1-319): stock now reports the real battery, charger state and temperature; kernel status file lags the chip, open; battery and charger gauges on one metrics port, 9479, served by `freestar-system --metrics` and also carrying stackd and camerad when they run (0.3.1-329); the opt-in lives in `/home/pi/freestar/system.env` and survives releases (0.3.1-332); Prometheus and Grafana seen working; stackd and camerad series seen through 9479 on the unit (2026-12-13); `freestar-camerad.service` and `freestar-stackd.service` ship, not enabled at boot (one `systemctl start` swaps stock for them and back; a stack and its traces through them seen on 0.3.1-346) | [`validation/power-status-on-unit.md`](validation/power-status-on-unit.md); opt-in low-battery park `freestar-system --park-below 5` (release 362, off by default in the image but ENABLED on the owner's unit via `system.env` from 2026-12-13; proven on the unit with a faked gauge: parks once per low episode, re-arms; `validation/power-status-on-unit.md`) |
| Stage 5: focus, filter wheel, polar alignment, mosaic, scheduler | view plans built and proved indoors (release 542, [`validation/view-plan-on-unit.md`](validation/view-plan-on-unit.md)); mosaic waits for a night recording; the rest not started (the 4g to 4i items overlap) | [`research/imager-roadmap.md`](research/imager-roadmap.md) |
| Stage 6: Bluetooth, ISP/GPU/Wi-Fi vendor modules | not started; separate, very large | [`research/imager-roadmap.md`](research/imager-roadmap.md) |

### Stage 4 phases

| Phase | State |
|---|---|
| 4a stacking library and `freestar-stack` | done; stacks stock's saved frames to within about 0.9 of stock's star signal-to-noise ([`validation/stack-on-unit.md`](validation/stack-on-unit.md)) |
| 4b camera owner (`freestar-camerad`) | done, proven on the unit |
| 4c live view (`freestar-viewd`, the 4800 frame protocol) | built, proven on the unit with a test client; the app run and some header words are open |
| 4d live stack (`freestar-stackd`) | built; sub-frames are skipped, and counted, when the album partition has under 64 MiB free (released: its `no_room` counter is on the unit); first sky run 2026-12-12: 35 of 35 frames solved and stacked on a tiled field, and the stacking library matches stock's on stock's own frames (signal-to-noise 1.03) ([`validation/sky-night-2026-12-13.md`](validation/sky-night-2026-12-13.md)); needs more tiles, |
| 4e dark library, single exposures | built, proven on the unit; the dark pick also matches the header gain (release 366; host-tested, not exercised on the unit); bias, flats and calibration-frame methods deferred |
| 4f recording and streams (AVI, RTSP) | documented cut; the switch-over must refuse those methods by name |
| 4g auto-focus | focus measure and fit proven on real sky (2026-12-12, [`validation/sky-night-2026-12-13.md`](validation/sky-night-2026-12-13.md)); sweep host-tested; the focuser driver (`focuser.rs`, on stock's `eaf.xml` position) is built and host-tested, and a +100 and back move ran on the unit 2026-12-13 ([`validation/focuser-on-unit.md`](validation/focuser-on-unit.md)); `start_auto_focuse` and `stop_auto_focuse` are in `freestar-stackd` and host-tested (not yet run on the unit); a sweep on sky is open; the sweep is centred on stock's `factory_focal_pos` (release 358; run on the unit indoors on 2026-12-13: moved to 1403, `no_stars`, focuser restored to 1563; a full sweep on stars is still to do) |
| 4h polar alignment, 4i goto centring and runs | not started; need clear nights |
| 4z switch-over | built and proved indoors on releases 389 and 391 (reboot with the flag set and a stackd crash included) (`docs/validation/handover-on-unit.md`): the front answers the camera methods from the stack and view daemons, with stock running camera-less; off by default (`/usr/lib/freestar/handover.sh on`). Needs the owner's app run (`docs/validation/app-run.md`), a reboot test and a night on stars |

Nothing in 4b to 4i reaches a user until 4z: those daemons are commands, not services, and run only with the stock world stopped.

## Releases

There are no published releases yet: you build the image yourself ([`../os/README.md`](../os/README.md)). The state of the maintainer's own
scope (which build it runs, what has been seen on it, what is still to be checked) is on its own page, [`unit-status.md`](unit-status.md).

## Debug tooling

Session recorder (debug only; designed and built 2026-12-15, released and used in the owner's app run on release 433, `validation/app-run.md`): `handover.sh record on|off` makes the front write the decrypted app session, bodies included, to a private file on the unit; `tools/validation/app_replay.py` replays a recording against a front and diffs replies and events by shape. Design: [`superpowers/specs/2026-12-15-app-session-recorder-design.md`](superpowers/specs/2026-12-15-app-session-recorder-design.md), plan: [`superpowers/plans/2026-12-15-app-session-recorder.md`](superpowers/plans/2026-12-15-app-session-recorder.md).

## Deferred items

Everything decided "not now" is in **[`research/deferred.md`](research/deferred.md)**, one row each with the date, the reason and where it gets
picked up. The ones that matter most now:

- Guest mode, master/client identity and the `Client` events (owner, 2026-12-10).
- Sensor temperature for dark-library naming (stock's source is the IMU, confirmed 2026-12-12; reading it needs the IIO buffer off) and the stock gain table beyond 80.
- Stock's non-linear bright-star stacking, and our mid-star flux about 20% below stock's.
- Auto-focus's focuser driver; bias, flats and calibration-frame methods; special stacking modes, AVI and RTSP.
- The app run and the wheel conditions of night test 3 (the header words read 2026-12-12: the last word looks like a frame index); the strace star-mode trace (night test 1: run indoors on 2026-12-13, which settled the raw node as `video1`; a running stack and the private ioctl payload still need stars).
- Bluetooth bypassing the front; a blind (no-hint) solve (whole-sky tiles are no longer needed: the astrometry.net fallback covers the sky).

## What is blocked on what

- **The app and a clear night:** the app's acceptance run (stacked picture, photo, recording, zoom, focus box, smart track, goto, mosaic); the maintainer's list is in [`unit-status.md`](unit-status.md).
- **A clear night and the owner present (older list, much now done):** on-sky proof of stacking, auto-focus, polar alignment, goto centring (4g to 4i), and
  [`validation/night-tests.md`](validation/night-tests.md) (including the strace star-mode trace and the 4800 header words).
- **The Seestar app:** the 4c app run and the 4z acceptance test. The app forces firmware upgrades on stock; it is never run against a stock boot.
- **Unknowns:** stock's non-linear bright-star stacking; the stock gain table beyond 80. See
  [`research/deferred.md`](research/deferred.md), which lists every deferral.

## Standing rules

Clean room (no ZWO code, binaries or captures in the repo); the observing site is private and never recorded; no slews toward the
Sun; Freestar daemons run only under a Freestar boot. Hardware tests on the scope are done by the maintainer's agent under standing permission.
