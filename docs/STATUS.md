# Project status

A high-level synopsis of where Freestar stands. **Last updated: 2026-12-16
current as work lands: each commit that moves a stage updates it. Detail lives in the linked documents; this is the map.

## What Freestar is

An open OS for the ZWO Seestar S50 (Rockchip RV1126). It boots beside the stock system, can be switched back at any time, and replaces
ZWO's closed userland piece by piece, behind a front that keeps the phone app working. Only one scope (the owner's) has run it.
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
| Album and thumbnails (4801) | done | [`validation/image-filer-reference.md`](validation/image-filer-reference.md) |
| **Stage 4: imaging** | in progress, below | [`superpowers/plans/2026-12-11-imaging-stage4.md`](superpowers/plans/2026-12-11-imaging-stage4.md) |
| Telemetry (metrics and traces for the owner's Grafana and Tempo) | done: proven on the unit 2026-12-12 (metrics scraped by the owner's Prometheus, frame traces in the owner's Tempo) | [`validation/telemetry-on-unit.md`](validation/telemetry-on-unit.md), [`telemetry/README.md`](telemetry/README.md) | [`superpowers/plans/2026-12-12-telemetry.md`](superpowers/plans/2026-12-12-telemetry.md) |
| Power status (charger temperature in the kernel driver) | done and proven on the unit 2026-12-13 (release 0.3.1-319): stock now reports the real battery, charger state and temperature; kernel status file lags the chip, open; battery and charger gauges on one metrics port, 9479, served by `freestar-system --metrics` and also carrying stackd and camerad when they run (0.3.1-329); the opt-in lives in `/home/pi/freestar/system.env` and survives releases (0.3.1-332); Prometheus and Grafana seen working; stackd and camerad series seen through 9479 on the unit (2026-12-13); `freestar-camerad.service` and `freestar-stackd.service` ship, not enabled at boot (one `systemctl start` swaps stock for them and back; a stack and its traces through them seen on 0.3.1-346) | [`validation/power-status-on-unit.md`](validation/power-status-on-unit.md); opt-in low-battery park `freestar-system --park-below 5` (release 362, off by default in the image but ENABLED on the owner's unit via `system.env` from 2026-12-13; proven on the unit with a faked gauge: parks once per low episode, re-arms; `validation/power-status-on-unit.md`) |
| Stage 5: focus, filter wheel, polar alignment, mosaic, scheduler | not started (the 4g to 4i items overlap) | [`research/imager-roadmap.md`](research/imager-roadmap.md) |
| Stage 6: Bluetooth, ISP/GPU/Wi-Fi vendor modules | not started; separate, very large | [`research/imager-roadmap.md`](research/imager-roadmap.md) |

### Stage 4 phases

| Phase | State |
|---|---|
| 4a stacking library and `freestar-stack` | done; stacks stock's saved frames to within about 0.9 of stock's star signal-to-noise ([`validation/stack-on-unit.md`](validation/stack-on-unit.md)) |
| 4b camera owner (`freestar-camerad`) | done, proven on the unit |
| 4c live view (`freestar-viewd`, the 4800 frame protocol) | built, proven on the unit with a test client; the app run and some header words are open |
| 4d live stack (`freestar-stackd`) | built; sub-frames are skipped, and counted, when the album partition has under 64 MiB free (not yet released); first sky run 2026-12-12: 35 of 35 frames solved and stacked on a tiled field, and the stacking library matches stock's on stock's own frames (signal-to-noise 1.03) ([`validation/sky-night-2026-12-13.md`](validation/sky-night-2026-12-13.md)); needs more tiles, |
| 4e dark library, single exposures | built, proven on the unit; the dark pick also matches the header gain (release 366; host-tested, not exercised on the unit); bias, flats and calibration-frame methods deferred |
| 4f recording and streams (AVI, RTSP) | documented cut; the switch-over must refuse those methods by name |
| 4g auto-focus | focus measure and fit proven on real sky (2026-12-12, [`validation/sky-night-2026-12-13.md`](validation/sky-night-2026-12-13.md)); sweep host-tested; the focuser driver (`focuser.rs`, on stock's `eaf.xml` position) is built and host-tested, and a +100 and back move ran on the unit 2026-12-13 ([`validation/focuser-on-unit.md`](validation/focuser-on-unit.md)); `start_auto_focuse` and `stop_auto_focuse` are in `freestar-stackd` and host-tested (not yet run on the unit); a sweep on sky is open; the sweep is centred on stock's `factory_focal_pos` (release 358; run on the unit indoors on 2026-12-13: moved to 1403, `no_stars`, focuser restored to 1563; a full sweep on stars is still to do) |
| 4h polar alignment, 4i goto centring and runs | not started; need clear nights |
| 4z switch-over | built and proved indoors on releases 389 and 391 (reboot with the flag set and a stackd crash included) (`docs/validation/handover-on-unit.md`): the front answers the camera methods from the stack and view daemons, with stock running camera-less; off by default (`/usr/lib/freestar/handover.sh on`). Needs the owner's app run (`docs/validation/app-run.md`), a reboot test and a night on stars |

Nothing in 4b to 4i reaches a user until 4z: those daemons are commands, not services, and run only with the stock world stopped.

## What is installed on the unit

Release 0.3.1-501-gba6f66a, installed and confirmed on 2026-12-16 (the app's EQ switch now changes the mount's mode, and the app gets the camera temperature). Not there yet under the hand-over: the stacked picture in the app. Before it, 495. Manual exposure, gain and brightness in scenery mode work with a test client. Zoom (2x, 4x), photo and video recording are built and proven with a test client; an edge seen once on one side of the picture is open. The app check is pending. The hand-over now has a scenery view (720x1280 video, about 9 pictures a second, automatic exposure and white balance, autofocus), proven with a test client: the app has played the test pattern, and the owner's check of the real picture and of autofocus is pending. Planet mode is not built ([`validation/video-encoder-on-unit.md`](validation/video-encoder-on-unit.md)). Earlier, on 467 (with the hand-over: a second view start, leaving and re-entering around a recording, and the reconnect query work from a test client; app check pending; see `docs/validation/app-tour-on-unit.md`. In 462: the app's Live-tab record button starts, shows stop and stops. In 455: auto-focus events as stock sends them; the owner saw "Autofocusing" in the app. In 451: the owner's app run showed the dark being taken and the capture staying in the view. fixes 446 throwing the app out of the view at the start of a continuous capture; the owner's app retest stayed in the view; with a matching master present it takes no dark, as stock. the front runs the wheel, dark or focus steps before a continuous capture, proven on the unit in both cases, indoors, over the app's signed session; not yet run from the app. In 437: the guider answers `pi_set_time`, `set_user_location` and `get_user_location`, proven on the unit; earlier in the day, in release 421: the front's debug session recorder and `handover.sh record`; the recorder was seen working on the unit through a driver using the app's signed session, with the hand-over off; the daytime arm-open run was not done, see `deferred.md`). Release 0.3.1-437-g6bcdd31 is installed (2026-12-15) and was run with the app by the owner the same day (connect, open arm, live view, 5-frame continuous capture, close arm: it worked, and the app leaves the capture screen; `validation/app-run.md`): `get_setting` with the hand-over on has stock's full 48 members (the front adds the camera ranges, `wide_cam` and the scenery range stock lacks without a camera; checked on the unit), and a stackd job's last event now frees the camera (fixes a 203 race). Release 0.3.1-429-g15e53fa before it: one view restart at a time, a view already running ends it, a stop of the view cancels it, and the recording flag is under `/run` (a reboot ends a recording); the capture was rerun on it and ended `Stack fail`, `View working`, `ContinuousExposure working`. Release 0.3.1-425-g4cd1b24 before it (installed 2026-12-15): the front starts the live view again when a continuous capture ends (proven on the unit over the app's signed session: `Stack fail`, `View working`, `ContinuousExposure working`; not yet seen in the app). The unit runs 433. Before it, release 0.3.1-414-ge3a0558, installed and confirmed on 2026-12-14 (the app's continuous capture in `freestar-stackd` with stock's event sequence including the `Exposure` events, the guider takes `scope_set_track_state` in the app's object form, and the live view's stop before a camera request is silent: all three host-tested; on the unit the app ran a 5-frame capture to its end, and then did not leave the capture screen and could not close the arm, which is open: stock restarts the live view when a continuous capture ends, ours does not). Before it, release 0.3.1-407-gd736ea3, installed and confirmed on 2026-12-14 (three fixes from the owner's dark-frame run, host-tested and not yet seen on the unit: a camera request stops the live view first, the stack hint falls back to the mount's position, and a stack stop no longer waits out the exposure). Before it, 0.3.1-401-g75ef13e, installed on 2026-12-14 (open arm `scope_move_to_horizon` and the full app joystick `scope_speed_move` in the guider, both built from a strace of the stock guider; both proved on the unit by the owner's app run (arm opened, joystick at both levels); the stackd and focus test refactors ship with it). Before it, 0.3.1-393-g06c0ab5, installed and confirmed on 2026-12-14 (the camera hand-over, off by default, with the whole-branch review fixes; the same kernel as 372). Before it, 0.3.1-391-g63bd0b7 (the dark temperature label fixed under the hand-over), 0.3.1-389-g2f4871a (the hand-over) and release 0.3.1-372-ga826711, installed and confirmed on 2026-12-14 (adds kernel patch 0005, the charger temperature from the stock 128-entry table: 17 C read on the unit against 15 C from the old formula; the first install of it used a stale initramfs, came up on stock, and was recovered by flashing p3 with `install-dev.sh --flash-boot` and arming one boot; before it, 0.3.1-369-gf37c7bc: adds the IMU sensor temperature, `freestar_sensor_temperature_celsius`, for dark names and picks; seen on the unit during an indoor stack: IMU 25.8 C, SoC zone 40.5 C; stock restored, IIO buffer still on; before it, 0.3.1-366-g0ac9f2b: adds the gain-aware dark pick; `system.env` with the park flag survived the update and the park came up armed after the reboot; before it, 0.3.1-362-gaec68cf: adds the opt-in low-battery park `freestar-system --park-below`, off by default; before it, 0.3.1-358-g107d998: adds the auto-focus sweep centred on stock's `factory_focal_pos`; before it, 0.3.1-354-ga603fc2: stackd: the disk-full guard, `start_auto_focuse`; `freestar-focus` in the image; on top of 0.3.1-346: kernel patch 0004, the charger state refreshed on a read, and the J2000 hint, over 0.3.1-343, which added the camerad and stackd units, never enabled, to 0.3.1-338: build caching and a Makefile on 0.3.1-332, whose `system.env` opt-in was seen to survive the install): 0.3.1-319 plus one metrics port (9479: battery and charger gauges, and the imaging daemons when they run) switched on by `FREESTAR_SYSTEM_ARGS` in `/home/pi/freestar/system.env`. 0.3.1-319 was the same as 0.3.1-311 plus kernel patch 0003 (the charger's `temp`, so stock reports the real battery; [`validation/power-status-on-unit.md`](validation/power-status-on-unit.md)). 0.3.1-311, on top of 0.3.1-300 (telemetry, stock gain in `freestar-stackd`'s headers) it fixes the
stock gain table: stock gain 80 is sensor gain 28, not 2, and stock 0, 20, 40, 60, 80, 100, 120, 160 and 200 are mapped, measured on the sky
([`validation/sky-night-2026-12-13.md`](validation/sky-night-2026-12-13.md)). Run on sky after the install, a 10 s live stack at stock 80 stacked 11 of 11
frames and, against stock's stack of the same field (4 frames), gave a signal-to-noise ratio of 1.56, which is 0.94 of stock's per frame (0.65 at the old gain 2).
The 2026-12-12 sky run (35 of 35 frames solved and stacked, a 40-frame soak, the stacking library at 1.03 of stock's on stock's own frames) was on 0.3.1-300.
The two dark masters made then were at sensor gain 2: moved aside on the unit and remade at 28 on 2026-12-13 (one, at 41 C; cooler ones come from a cold-night dark run). Installing and testing on the scope is standing practice, one release at a time.

## Debug tooling

Session recorder (debug only; designed and built 2026-12-15, not yet released or run on the unit): `handover.sh record on|off` makes the front write the decrypted app session, bodies included, to a private file on the unit; `tools/validation/app_replay.py` replays a recording against a front and diffs replies and events by shape. Design: [`superpowers/specs/2026-12-15-app-session-recorder-design.md`](superpowers/specs/2026-12-15-app-session-recorder-design.md), plan: [`superpowers/plans/2026-12-15-app-session-recorder.md`](superpowers/plans/2026-12-15-app-session-recorder.md).

## Deferred items

Everything decided "not now" is in **[`research/deferred.md`](research/deferred.md)**, one row each with the date, the reason and where it gets
picked up. The ones that matter most now:

- Guest mode, master/client identity and the `Client` events (owner, 2026-12-10).
- Sensor temperature for dark-library naming (stock's source is the IMU, confirmed 2026-12-12; reading it needs the IIO buffer off) and the stock gain table beyond 80.
- Stock's non-linear bright-star stacking, and our mid-star flux about 20% below stock's.
- Auto-focus's focuser driver; bias, flats and calibration-frame methods; special stacking modes, AVI and RTSP.
- The app run and the wheel conditions of night test 3 (the header words read 2026-12-12: the last word looks like a frame index); the strace star-mode trace (night test 1: run indoors on 2026-12-13, which settled the raw node as `video1`; a running stack and the private ioctl payload still need stars).
- Bluetooth bypassing the front; the whole-sky solver tiles and a blind-solve fallback.

## What is blocked on what

- **A clear night and the owner present:** on-sky proof of stacking, auto-focus, polar alignment, goto centring (4g to 4i), and
  [`validation/night-tests.md`](validation/night-tests.md) (including the strace star-mode trace and the 4800 header words).
- **The Seestar app:** the 4c app run and the 4z acceptance test. The app forces firmware upgrades on stock; it is never run against a stock boot.
- **Unknowns:** stock's non-linear bright-star stacking; the stock gain table beyond 80. See
  [`research/deferred.md`](research/deferred.md), which lists every deferral.

## Standing rules

Clean room (no ZWO code, binaries or captures in the repo); the observing site is private and never recorded; no slews toward the
Sun; Freestar daemons run only under a Freestar boot. Hardware tests on the scope are done by the maintainer's agent under standing permission.
