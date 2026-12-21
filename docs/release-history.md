# Release history

Every release installed on the maintainer's unit (current state: [`unit-status.md`](unit-status.md)), newest first, as it was written in `STATUS.md` before the unit's state moved to its own page. Moved here word for word (only line breaks added); entries from the early releases run together because
they were written as one paragraph. The evidence for each is in `validation/`.

Release 0.3.1-649-gcad7864, installed 2026-12-19 (646 plus: a view plan opens the wheel after each item's stack and a stack's `View` event reports the LP filter; host-tested, seen only to boot and answer, the plan itself needs a night).

- Before that 0.3.1-646-g63b5fb2, installed 2026-12-19 (642 plus: a goto solves on 2 s frames as stock does, the Moon view is an RTSP video like stock's with its exposure held at 3 ms; a 75-minute M42 stack through the hand-over took 458 of 459 frames with none dropped, memory flat, 29 C; `docs/validation/night-2026-12-18.md`).

- Before that, 0.3.1-642-g7814300, installed 2026-12-18 (639 plus the fixes from the encoder code review: a stalled client ends a stream, the frame ring is reserved and old ones swept, x264 fallback at the same size; 22.9 pictures a second at 1x, same as 639): the scenery stream and recordings are 1080x1920 High profile from the SoC's hardware H.264 encoder (Rockchip MPP built encoder-only from a pinned community fork, `os/mpp/`; x264 at 720x1280 remains the fallback), at 23 pictures a second at 1x in daylight (stock 30; was 9; NEON colour stage, camerad and viewd hand frames over in shared memory, design `specs/2026-12-18-camera-shm-handoff-design.md`); 2x and 4x keep stock's 536x960 and 264x480. The owner's app check of photo, recording and zoom on this release is pending; the 4x shear on moving needles is in stock's recording too.

- Before it, 612 (installed and confirmed on 2026-12-18; the scenery autofocus sweep also sends stock's `FocuserMove` pair per step; the owner's focus box check is open).

- Before it, 610 (the scenery view state carries stock's `AutoFocus` member; seen on the unit: working with center [540, 960], then complete).

- Before it, 608 (2026-12-18) (the settings carry the focus box center [540, 960] while stock has no camera; seen on the unit).

- Before it, 606: the scenery picture has stock-like contrast and its focus events name the middle of the picture (the app draws its focus box there).

- Before it, 600 (2026-12-17): a `solar_sys` view also takes the app's manual exposure and gain and reports `target_type`, `planet_correction`, `scan_planet_tip` and `manual_exp` in its state (seen on the unit indoors; the 4800 header counts images).

- Before it, 597: Moon mode first cut (`solar_sys` view: a star view's frames at a guessed 10 ms; a Moon goto slews twice with stock's events and no solve; planets still answer 207; host-tested, the view seen on the unit indoors, the goto not seen on the sky).

- Before it, 588: a stack that arrives without a name is filed under the view's target name (seen on the unit: `ZNameTest_sub`); the wide solve extracts again without the opening step when a frame gives too few stars (a hazy 0.5 s frame solved blind on the unit).

- Before it, 585: the goto makes one whole-sky solve (stock's astrometry.net) and syncs to it when its hinted solve fails or lands far away, as stock does (host-tested and replayed on the unit; not yet seen live: the sky clouded over).

- Before it, 579: the live view is back 0.86 s after a continuous capture (it was 30.8 s: stackd held the camera connection open).

- Before it, 577: the stacked picture is sharpened to stock's star width (a luminance Richardson-Lucy step; 2.67 px against stock's 2.63 on the Double Cluster frames, checked on the unit with `freestar-stack`; the live stack uses the same code but was not run on stars), traces for camerad and the guider behind `--otlp` (host-tested).

- Before it, 568 (`0.3.1-574` was installed for an hour with a flawed first version of the step and was replaced): the star autofocus reaches each position from above, sends stock's graph events and moves the focuser through stock (seen indoors; a sweep on stars waits for a night).

- Before it, 561: per-axis rates (PR 5, merged) run on the unit with their guards (direction signs, horizon stop, lease, close and exclusivity all seen), and a rate counts as running before its commands go out.

- Before it, 558: a photo no longer stops the stream (longest gap around a photo 0.17 s, was a 0.73 s stall), a DESCRIBE after a zoom waits 6 s for the first frame (1.89 s measured at the longest exposure).

- Before it, 554: a frame with no star tile for its sky is solved with stock's astrometry.net, read in place from the stock root (proved on the unit: 11 of 11 solvable saved frames, median 1.0 arcsec from the tile solve, about 0.84 s each; the sky proof of a goto and a plan item waits for a clear night).

- Before it, 548: the guider refuses a goto within 30 degrees of the Sun itself (proved on the unit: a raw `scope_goto` at the Sun's position answered 207 "too close to the sun" and the arm did not move), a plan item honours `stack_total_sec`.

- Before it, 545: the LP filter survives the darks (wheel back to 2, proved on the unit), a recording checks for disk room on every picture.

- Before it, 542: view plans under the hand-over (`set_view_plan` runs on the front: window, goto, stack, park; indoor-proved, no stack yet because the solve fails indoors; mosaic still stock's).

- Before it, 534: the goto and scenery review leftovers (host-tested; the unit smoke-test: an RTSP request with a body, a recording, the view).

- Before it, 530: a stack's stop gives up the exposure in flight, so the live view can start 1.4 s later (was 10 to 18 s; measured on the unit with a 10 s exposure, three runs; the app has not run it).

- Before it, 527: the light-pollution filter survives a capture's opening steps and its frames are named `LP` (file name seen on the unit; the wheel steps host-tested).

- Before it, 523, installed 2026-12-16: a goto that ends now tells the app the view is exposing again (the app stayed in the goto on 521; on 523 the owner left it from the app).

- Before it, 521: leaving the goto screen after a failed goto is fixed (found in the app's first goto; the app check of the fix is pending).

- Before it, 519, installed the same day: the app's goto under the hand-over (move, measure, correct, never near the Sun). Proven indoors with a test client: slew, Sun refusal, stop, park mid-slew ([`validation/goto-on-unit.md`](validation/goto-on-unit.md)); centering needs stars and solver tiles, and the app has run it once, on 519.

- Before it, 0.3.1-510-gbc0d600: the scenery review's five fixes (host-tested), and the app's goto is refused under the hand-over (seen on the unit) until the goto was built.

- Before it, 503 (the app's EQ switch changes the mount's mode, the app gets the camera temperature, and `get_stacked_img` sends the stacked picture: proven with a test client, not yet in the app).

- Before it, 501. Manual exposure, gain and brightness in scenery mode work with a test client. Zoom (2x, 4x), photo and video recording are built and proven with a test client; an edge seen once on one side of the picture is open. The app check is pending. The hand-over now has a scenery view (720x1280 video, about 9 pictures a second, automatic exposure and white balance, autofocus), proven with a test client: the app has played the test pattern, and the owner's check of the real picture and of autofocus is pending. Planet mode is not built ([`validation/video-encoder-on-unit.md`](validation/video-encoder-on-unit.md)). Earlier, on 467 (with the hand-over: a second view start, leaving and re-entering around a recording, and the reconnect query work from a test client; app check pending; see `docs/validation/app-tour-on-unit.md`. In 462: the app's Live-tab record button starts, shows stop and stops. In 455: auto-focus events as stock sends them; the owner saw "Autofocusing" in the app. In 451: the owner's app run showed the dark being taken and the capture staying in the view. fixes 446 throwing the app out of the view at the start of a continuous capture; the owner's app retest stayed in the view; with a matching master present it takes no dark, as stock. the front runs the wheel, dark or focus steps before a continuous capture, proven on the unit in both cases, indoors, over the app's signed session; not yet run from the app. In 437: the guider answers `pi_set_time`, `set_user_location` and `get_user_location`, proven on the unit; earlier in the day, in release 421: the front's debug session recorder and `handover.sh record`; the recorder was seen working on the unit through a driver using the app's signed session, with the hand-over off; the daytime arm-open run was not done, see `deferred.md`). Release 0.3.1-437-g6bcdd31 is installed (2026-12-15) and was run with the app by the owner the same day (connect, open arm, live view, 5-frame continuous capture, close arm: it worked, and the app leaves the capture screen; `validation/app-run.md`): `get_setting` with the hand-over on has stock's full 48 members (the front adds the camera ranges, `wide_cam` and the scenery range stock lacks without a camera; checked on the unit), and a stackd job's last event now frees the camera (fixes a 203 race). Release 0.3.1-429-g15e53fa before it: one view restart at a time, a view already running ends it, a stop of the view cancels it, and the recording flag is under `/run` (a reboot ends a recording); the capture was rerun on it and ended `Stack fail`, `View working`, `ContinuousExposure working`. Release 0.3.1-425-g4cd1b24 before it (installed 2026-12-15): the front starts the live view again when a continuous capture ends (proven on the unit over the app's signed session: `Stack fail`, `View working`, `ContinuousExposure working`; not yet seen in the app). The unit runs 433.

- Before it, release 0.3.1-414-ge3a0558, installed and confirmed on 2026-12-14 (the app's continuous capture in `freestar-stackd` with stock's event sequence including the `Exposure` events, the guider takes `scope_set_track_state` in the app's object form, and the live view's stop before a camera request is silent: all three host-tested; on the unit the app ran a 5-frame capture to its end, and then did not leave the capture screen and could not close the arm, which is open: stock restarts the live view when a continuous capture ends, ours does not).

- Before it, release 0.3.1-407-gd736ea3, installed and confirmed on 2026-12-14 (three fixes from the owner's dark-frame run, host-tested and not yet seen on the unit: a camera request stops the live view first, the stack hint falls back to the mount's position, and a stack stop no longer waits out the exposure).

- Before it, 0.3.1-401-g75ef13e, installed on 2026-12-14 (open arm `scope_move_to_horizon` and the full app joystick `scope_speed_move` in the guider, both built from a strace of the stock guider; both proved on the unit by the owner's app run (arm opened, joystick at both levels); the stackd and focus test refactors ship with it).

- Before it, 0.3.1-393-g06c0ab5, installed and confirmed on 2026-12-14 (the camera hand-over, off by default, with the whole-branch review fixes; the same kernel as 372).

- Before it, 0.3.1-391-g63bd0b7 (the dark temperature label fixed under the hand-over), 0.3.1-389-g2f4871a (the hand-over) and release 0.3.1-372-ga826711, installed and confirmed on 2026-12-14 (adds kernel patch 0005, the charger temperature from the stock 128-entry table: 17 C read on the unit against 15 C from the old formula; the first install of it used a stale initramfs, came up on stock, and was recovered by flashing p3 with `install-dev.sh --flash-boot` and arming one boot; before it, 0.3.1-369-gf37c7bc: adds the IMU sensor temperature, `freestar_sensor_temperature_celsius`, for dark names and picks; seen on the unit during an indoor stack: IMU 25.8 C, SoC zone 40.5 C; stock restored, IIO buffer still on; before it, 0.3.1-366-g0ac9f2b: adds the gain-aware dark pick; `system.env` with the park flag survived the update and the park came up armed after the reboot; before it, 0.3.1-362-gaec68cf: adds the opt-in low-battery park `freestar-system --park-below`, off by default; before it, 0.3.1-358-g107d998: adds the auto-focus sweep centered on stock's `factory_focal_pos`; before it, 0.3.1-354-ga603fc2: stackd: the disk-full guard, `start_auto_focuse`; `freestar-focus` in the image; on top of 0.3.1-346: kernel patch 0004, the charger state refreshed on a read, and the J2000 hint, over 0.3.1-343, which added the camerad and stackd units, never enabled, to 0.3.1-338: build caching and a Makefile on 0.3.1-332, whose `system.env` opt-in was seen to survive the install): 0.3.1-319 plus one metrics port (9479: battery and charger gauges, and the imaging daemons when they run) switched on by `FREESTAR_SYSTEM_ARGS` in `/home/pi/freestar/system.env`. 0.3.1-319 was the same as 0.3.1-311 plus kernel patch 0003 (the charger's `temp`, so stock reports the real battery; [`validation/power-status-on-unit.md`](validation/power-status-on-unit.md)). 0.3.1-311, on top of 0.3.1-300 (telemetry, stock gain in `freestar-stackd`'s headers) it fixes the
stock gain table: stock gain 80 is sensor gain 28, not 2, and stock 0, 20, 40, 60, 80, 100, 120, 160 and 200 are mapped, measured on the sky
([`validation/sky-night-2026-12-13.md`](validation/sky-night-2026-12-13.md)). Run on sky after the install, a 10 s live stack at stock 80 stacked 11 of 11
frames and, against stock's stack of the same field (4 frames), gave a signal-to-noise ratio of 1.56, which is 0.94 of stock's per frame (0.65 at the old gain 2).
The 2026-12-12 sky run (35 of 35 frames solved and stacked, a 40-frame soak, the stacking library at 1.03 of stock's on stock's own frames) was on 0.3.1-300.
The two dark masters made then were at sensor gain 2: moved aside on the unit and remade at 28 on 2026-12-13 (one, at 41 C; cooler ones come from a cold-night dark run). Installing and testing on the scope is standing practice, one release at a time.
