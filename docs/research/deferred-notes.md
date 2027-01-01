# Deferred work: notes

The evidence and history behind each open row of [`deferred.md`](deferred.md), under the same id. Added to as the work goes; a closed item's notes are deleted (git keeps them).

## D06 · Frame quality gate: tune the thresholds on the sky

Tags: night. Status: partly done. Was row 25 of the old table.

**Item.** Frame quality gate: the thresholds (a frame is poor under 0.5 of the median star count, or over 1.3 times the median star width or elongation, after 5 frames; the width figure was tuned on the sky 2026-12-20, the elongation figure has not been seen against real trailing) and the gate costs a second star extraction per frame. BUILT 2026-12-20 (design `superpowers/specs/2026-12-20-frame-quality-gate-design.md`), SEEN ON THE SKY 2026-12-20 (`validation/night-2026-12-20.md`): +200 steps of defocus dropped 2 frames at 1.5, +500 dropped 4 in a row, both `poor_quality`, and the flags decided what was saved. Stock has no `set_stack_setting` (103); the two flags are read from `get_setting`'s `stack` block when a stack starts, so changing them mid-stack applies to the next stack

Night 2026-12-22: with deliberate nudges, no nudged frame was rejected (stars seen twice, up to 40 arcseconds), and a stack that began drifting took its trails as the baseline (`validation/night-2026-12-22.md`). The thresholds are relative, so neither is a tuning matter: a jump shows as two stars rather than a long one, and needs a measure of its own.

2026-12-30: a stack of M97 began with the mount still (D104); the first eight frames, streaks 7 to 9 times longer than wide, went in during the warm-up and every star of the stack carried a line. Frames over an elongation of 3 are now dropped from the first.

2027-01-01, on the unit: a stack started through the front with tracking off dropped all 9 of its trailed 10 s frames and stacked none; with tracking turned on, the next 11 stacked. Left: the measure for doubled stars.

**Deferred.** 2026-12-20

**Why.** what stock itself counts as a failed frame is not known, and no poor frame has been seen on the sky

**Picked up in.** a clear night: stack through a passing cloud or a tracking slip, read the drops and the saved sub-frames, tune the three numbers; fold the measure into the solve result if the extra extraction shows in the frame time

## D08 · Photometry screen: no daemon handles its nine methods

Tags: night, owner. Status: open. Was row 27 of the old table.

**Item.** Photometry, the app's third star-mode screen (with Continuous capture and Live): no Freestar daemon handles its nine methods (`check_photometry`, `set_photometry`, `get_photometry_plot`, `_result`, `_result_json`, `_stars`, `_wcs`, `get_saved_photometry_stars`), so under the hand-over they go to the stock imager, which has no camera and no stack. Tried in the app 2026-12-20 with the session recorder on (recording deleted): the screen showed a preview (served by us) and a record button that did nothing; the only photometry request the app sent was `check_photometry`, and the stock imager answered 318 `device not connected` (twice), after which the app asked for nothing more. The spec card says `check_photometry` starts a star-view stage (stage 5) at a 2 s exposure, with optional `magV` (limit magnitude, 13.0) and `offsetDeg` (2.5); what the record button sends after a good answer is unknown. The album root holds a `photometry.json` on stock

**Deferred.** 2026-12-20

**Why.** DEFERRED 2026-12-20: the owner does not use Photometry, so it stays unbuilt

**Picked up in.** if anyone needs it: first record the screen's calls after a good `check_photometry` answer on a stock boot (hand-over off), then design it; it needs the solver and a star catalog

## D09 · Polar alignment under the hand-over (stock has no camera then)

Done 2026-12-30: each figure moves as the app's arrow says, seen by the maintainer turning the knobs (`docs/validation/polar-align-on-unit.md`).

Tags: night. Status: partly done. Was row 28 of the old table.

**Done, host-tested only (2026-12-27).** The whole EQ three-point procedure as the app drives it (`daemons/front/src/polar_run.rs`, `polar.rs`, `polar_math.rs`), from a recording of a stock run. Run once on the sky 2026-12-28 on a contributor's unit (`validation/polar-align-on-unit.md`): the turns went west, fixed, then both went east and the error came down as the knobs were turned.

**Not done.** The one-star form (`is_one_star`; it gets an error under the hand-over); resuming a paused run (stock resumes on a start without `restart`; ours refuses it unless the three points were taken), `clear_polar_align`, `get_3p_pa_state` and the rest of the 12 (the app did not send them in the recording); `Exposure` and `PlateSolve` progress events during a run. `next_spot` checks only the far end of a retry move. A base that is not level makes the figure read low after a large azimuth correction: take the three points again. Three points within about 10 degrees of the pole would be too close for a circle (a run starts near the zenith, so only a site near a pole). In the southern hemisphere the sign of `x` is unproven (ours follows increasing azimuth; stock was recorded in the north only), and so is the direction of the turns: the front asks a negative angle at every site, seen to go east in the north only; if the mount does not reverse its east and west moves by hemisphere, a southern run turns west. A stop during a solve lets go of the camera only when the solve returns (up to about 30 s; a restart meanwhile is busy). The app closing its connection does not end a run (stock ends it). A third point solved by the astrometry.net fallback (above the tiles, declination over about 54) has a roll good to a degree only, which the 0.2 degree test may reject.

**Item.** Polar alignment under the hand-over (stage 4h, the 12 `*polar_align*`, `3p_pa` and `check_pa_alt` methods): with the hand-over on they go to the stock imager, which has no camera, so the app's Polar Align screen cannot work. Design notes 2026-12-20: three-point axis fit from solves at turned RA positions, error as azimuth and altitude arcseconds (stock's `pa_error`), live update by re-solving (stock reads the motion sensor, which the stock imager holds); the solver tiles stop at declination 54, so pole fields would use the astrometry.net fallback, not yet timed

**Deferred.** 2026-12-20

**Why.** the owner aligns by laser on Polaris and does not use the app's screen, so it is parity only; with the hand-over off stock's own screen should still work (not tried)

**Picked up in.** if the owner wants a precision check, or a non-stock client needs it

## D12 · Guest mode (8-client cap, guest method table)

Tags: host. Status: open. Was row 31 of the old table.

**Item.** Guest mode: the 8-client cap, the five-method guest table, `set_setting guest_mode` taking effect, closing guests when it goes off

**Deferred.** 2026-12-10 (owner)

**Why.** relayed clients are local to the stock imager, so its guest mode cannot apply behind the front; the owner does not need it yet

**Picked up in.** a front stage that owns `set_setting` and the client table; behavior in `docs/validation/imager-request-surface.md` (Guest table, Guest mode)

## D13 · Master claim and release, client identity

Tags: host. Status: open. Was row 32 of the old table.

**Item.** Master claim and release (`master_cli`), client identity (`cli_name`, `cli_uuid`), `Client` events, MAC-based master restore

**Deferred.** 2026-12-10 (owner)

**Why.** same as guest mode

**Picked up in.** same as guest mode

## D14 · Guider limit warning: built, not yet seen or heard on the unit

Tags: indoors, owner. Status: partly done.

**Done, host-tested (2026-12-28).** The only sound the stock guider asks for is the mount-limit warning of a manual move (spec R26a; one call site in its binary). Ours now sends the `Alert` and asks the imager on 4701 for the prompt, unless `beep_volume` is `close`, `dark_mode` is on, or the settings cannot be read. On the unit 4701 answers `get_setting` with both.

**Left.** A manual move that reaches a limit, with sound on and someone listening; and the same with sound off, silent. Nudges of about 2 degrees from park reached no limit; a longer turn needs the cable off. Sounds the stock imager makes for its own views and stacks, which are Freestar's under the hand-over, are not covered and not listed.

**Deferred.** 2026-12-09

**Picked up in.** an indoor session with the owner

## D16 · Send spec corrections upstream

Tags: owner. Status: open. Was row 35 of the old table.

**Item.** Sending spec corrections upstream (main table 275 vs 264/269, 4701 `play_sound`, magnetometer thread exits on `EINTR`)

**Deferred.** 2026-12-10

**Why.** not blocking

**Picked up in.** any time

## D20 · Network group (pi_station_*, pi_set_ap, ...) stays with stock

Tags: indoors, owner. Status: open. Was row 39 of the old table.

**Item.** The network group (`pi_station_*`, `pi_set_ap`, `pi_get_ap*`, `pi_set_5g`, `set_wifi_country`, `check_internet`, `remote_*`, `pi_encrypt`) and `enc1:` field decryption in the front

**Deferred.** 2026-12-10 (owner)

**Why.** the stock world still runs Wi-Fi (`wpa_supplicant`, `network.sh`, hostapd); a partial takeover means two controllers or getters that disagree with setters

**Picked up in.** its own stage after stage 1: replace the stock network scripts as one piece, owner present for every change

## D21 · Power methods (pi_reboot, pi_shutdown) stay with stock

Tags: indoors. Status: open. Was row 40 of the old table.

**Item.** Power methods (`pi_reboot`, `pi_shutdown`) in Freestar; they stay with stock

**Deferred.** 2026-12-10 (stage 1)

**Why.** stage 1's root helper was dropped: the stock shutdown sequence homes the mount with a vendor tool, and there is no single stock method Freestar could call first

**Picked up in.** a later power stage

## D25 · Bluetooth (air_ble) bypasses the front

Tags: indoors. Status: open. Was row 44 of the old table.

**Item.** Bluetooth bypasses the front: `air_ble` (running under a Freestar boot) relays a client's requests to `localhost:4700`, so they reach the stock imager unfiltered, `refuse` methods included

**Deferred.** 2026-12-10 (from `docs/CAMERA_SPEC.md`)

**Why.** on fw 4.27 a central connected without pairing and `air_ble`'s own app-level check refused ordinary methods (fw 7.x not tested; `superpowers/specs/2026-12-21-wifi-ble-open-stack-design.md` 2.2); replacing or filtering the Bluetooth bridge is stage 6 work (2026-12-23: with `air_ble` stopped the app connected over station Wi-Fi and worked; the owner believes Bluetooth only serves first-time Wi-Fi pairing. Decided 2026-12-23: leave it running as stock.)

**Picked up in.** stage 6 (radio), or sooner by stopping `air_ble` under Freestar if the owner does not use Bluetooth

## D26 · Stock Bluetooth firmware update path under a Freestar boot

Tags: host. Status: open. Was row 45 of the old table.

**Item.** Whether the stock Bluetooth firmware update path (one RSA signature check, per `docs/CAMERA_SPEC.md`) can install anything under a Freestar boot

**Deferred.** 2026-12-10 (from `docs/CAMERA_SPEC.md`)

**Why.** not yet read; the update docs cover only the 4350 updater

**Picked up in.** an updates pass: read `air_ble`'s update handling for names and paths only, then decide whether to stop it

## D31 · Special stacking modes (comet, star trails, meteors, star removal, AVI)

Tags: host. Status: partly done. Was row 50 of the old table.

**Item.** Special stacking modes: comet, mosaic stacking, star trails, meteor and trail detection, star removal; AVI and planet recording (the scenery view's RTSP stream and mp4 recording were built 2026-12-18)

**Deferred.** 2026-12-11 (stage 4 plan, owner agreed)

**Why.** not needed for a stock-equivalent live stack, and each is a sizeable algorithm of its own

**Done 2026-12-28.** Star trails and a streak picture (satellites, planes, meteors): `freestar-stack --trails` and `--streaks` on saved
sub-frames (`specs/2026-12-28-trails-streaks-design.md`, `validation/stack-on-unit.md`). Comet stacking stays deferred (owner, 2026-12-28).
Also not done: a way to capture untracked frames for long trails, and anything in the app.

**Picked up in.** after 4z, one at a time, if wanted

## D40 · Telemetry beyond metrics

Tags: host. Status: partly done. Was row 59 of the old table.

**Item.** Telemetry beyond metrics

Log shipping, listed above as not done, is done and seen on the unit (release 719, `freestar-logship.service`).

**Deferred.** 2026-12-12 (owner asked for a plan)

**Why.** Traces: DONE 2026-12-17, host-tested and SEEN ON THE UNIT 2026-12-17 (release 588, the owner's Tempo over plain `http://host:4318`; spans for camerad `stream` (exposure, gain, frames), guider `request` (method, code) and stackd `frame`/`capture`/`solve`/`stack` reached it; the exporter is http only, so a Tempo behind https needs its plain OTLP port), for `freestar-camerad` (one span for each capture and each stream, with its settings and frame count) and the guider (one span for each request: the method from a fixed list, else `other`, the reply code, never parameters or replies); each takes `--otlp URL`, from `camerad.env` or `guider.env` under `/home/pi/freestar` (stackd already had them). NOT done for the front: a request goes out on one thread and its reply comes back on another, so a span has to be kept with the request's in-flight record in the core of the relay, a change that is not worth the risk until a latency question needs it; log shipping from journald to VictoriaLogs (needs a forwarder; the second VictoriaLogs datasource points at `localhost:9428` and is refused); (the IMU temperature is a metric since 2026-12-13, `freestar_sensor_temperature_celsius`); guider, front and updater metrics; TLS and authentication on the metrics port. Review minors (2026-12-12): drops that never reach the solver (`not_grbg`, `size_mismatch`) add a 0 s observation to the solve histogram; the `freestar_stack_frames` gauge keeps the old count after a restart until a frame stacks; a stop that interrupts the camera stream counts as a failed frame; the accept loop has no drop guard on its client count and spins on a persistent accept error (EMFILE); NaN or infinite observations render invalid text; the README example binds `0.0.0.0`.

**Picked up in.** metrics first; `docs/superpowers/plans/2026-12-12-telemetry.md`

## D49 · Spec events we do not send (imager functions, imager plumbing, guider)

Tags: host, day. Status: open.

**Item.** The registry rows marked `to-build` in `daemons/events/registry.json`, in three groups:
- Functions we do not have: `AutoExp`, `BatchStack`, `PlanetStack`, `FindStar`, `ScanSun`, `ObjectTrack`, `CheckPhotoMetry`, `ExportImage`, `GoPixel`, `Sleep`, and `Annotate` (`get_annotate_result` is answered, but no event is sent). Smart track (following a subject, `ObjectTrack`) needs stock recorded doing it.
- Imager plumbing: `Alert` kinds other than the connection limit and the manual-move limits, `AppStateChange`, `CameraStateChange`, `AutoOpenDevice`, `SelectCamera`, `SecondView`, `ViewTargetNameChanged`. A view service restart freezes the app's picture with no event; backing out recovers (`docs/validation/app-tour-on-unit.md`).
- Guider: `AppState`, `AutoCloseMount`, `AutoOpenCamera`, `MountConnection`, `StarPos`, `Temperature` (the last two need guide-camera state the guider does not hold).

**Deferred.** 2026-12-21

**Why.** The functions behind them are not built, and none of the rest is known to be needed by the app.

**Picked up in.** When a function is built or the app is seen to want one: add the constructor in `daemons/events` and change the registry row to `ours`.

## D57 · AutoFocus events (partly done)

Tags: night, owner. Status: partly done. Was row 77 of the old table.

**Item.** PARTLY DONE 2026-12-17 (release 568): ours now sends `AutoFocus` `working` with `result` (`x_scale`, `y_scale`, `points`, `status_flag` 1) after every sample, host-tested; each move waits by the clock (0.8 s plus 1.5 ms a step), so a sweep takes about 12 s, nearer stock's 17 to 24 s. Seen 2026-12-18 on stars: a sweep in the Double Cluster took 19 s, 9 samples from 1403 to 1723, best 1591 (stock's 17 to 24 s). Not seen: the app drawing the graph. Was: Auto-focus curve: stock sends `AutoFocus` `working` events with a `result` (`x_scale`, `y_scale`, `points`, `status_flag`) after each sample of the sweep; ours sends none. Also our sweep takes about 3 s where stock took 24 s indoors

Night 2026-12-22 (`validation/night-2026-12-22.md`): a sweep on the Double Cluster completed in 31 s with a clean curve after release 837 (the sweep had measured frames queued before each move). Left: the app drawing the graph, and stock's result on the same field.

Night 2026-12-22: stock on the same field agreed (ours 1567 and 1570, stock 1570 and 1565). Left: the app drawing the graph.

2026-12-26 on the sky, in EQ: a sweep on M34 took 29 s, 9 samples from 1403 to 1723 with a clean V (minimum at 1563), and left the focuser at 1571.

2026-12-28, a contributor's unit: the app showed nothing during a sweep (`validation/polar-align-on-unit.md`).

**Deferred.** 2026-12-15

**Why.** Not seen to matter indoors (flat curve); the owner saw the "Autofocusing" label. The sweep's quality against stock needs stars

**Picked up in.** A clear night: compare the focus result, and the app's graph, with stock

## D58 · Initialise before a record-button stack that has a master

Tags: owner. Status: open. Was row 78 of the old table.

**Item.** Stock runs `Initialise` (wheel, focus) before the first stack of a session; ours never does for a record-button stack that has a master

Why the stop stayed dimmed is now known: the app needs the opening events (`daemons/front/src/initialize.rs`, `run`). Ready to pick up.

**Deferred.** 2026-12-15

**Why.** With the opening steps in front the app's stop stayed dimmed (why is not known), and the rule stock uses is not known

**Picked up in.** Find which part of our opening steps upset the app, then run them once per session

## D59 · Planet mode and the rest of Moon mode

Tags: night, owner. Status: partly done. Was row 79 of the old table.

**Item.** Planet mode, and the rest of Moon mode (`solar_sys`) under the hand-over. MOON FIRST CUT BUILT 2026-12-17 (with the app's manual exposure and gain, and the view state's `target_type`, `planet_correction`, `scan_planet_tip` and `manual_exp`) (design `superpowers/specs/2026-12-17-moon-mode-design.md`, plan `superpowers/plans/2026-12-17-moon-mode.md`), host-tested: `viewd` starts a `solar_sys` view (a star view's raw frames at `SOLAR_START`, 10 ms and gain 0, a guess); the front slews twice and sends stock's recorded events with no solve, then the failed `AutoFocus`; a planet still answers 207

2026-12-26, in EQ: the Moon button (no coordinates) slewed and centered the disc on its own (1.06 degrees to 0.03, the disc lost once and found again); a frame of the video showed the whole Moon sharp and centered.

Moon view zoom is not built: the view daemon holds it at 1x (from D02; the app's request is not recorded).

**Deferred.** 2026-12-16

**Why.** Not seen on the sky (the scope is inside). ANSWERED 2026-12-18 on the Moon: stock's Moon view is an RTSP video (H.264 1080 x 1920, 30 fps, port 4554, auto exposure), not 4800 frames; ours became the same (design `superpowers/specs/2026-12-18-moon-video-view-design.md`, release 646: the scenery stream with the exposure held at 3 ms unless the app changes it). The disc was seen centered on 2026-12-26 (below). Open:  what `planet_correction` and `scan_planet_tip` do and whether stock centers on the disc; the Moon's tracking rate; planets (needs a recording with one up); stacking in this mode

**Picked up in.** Record stock's Moon and planet sessions on a clear night (camera trace with an approved strace window), then extend

## D61 · Scenery picture turns purple or gets a strip on the left

Tags: day. Status: open. Was row 81 of the old table.

**Item.** Scenery picture sometimes turns purple, or has a strip down the left that differs from the rest (release 490)

**Deferred.** 2026-12-16

**Why.** Seen twice, not reproduced on demand (and not in 14 more daylight cycles on 2026-12-18, `validation/scenery-daylight-2026-12-18.md`): direct camera streams with stalls and exposure changes, and many view sessions with autofocus, zoom, photo and video, were all normal. Likely the sensor frame arriving shifted by some rows (an odd shift swaps the color order; red and blue were exactly equal with green low). Stopping and starting the view cleared it Manual exposure shows a purple tint in very dim or very short pictures: probably noise clipped unevenly, not proven

**Picked up in.** When it is seen again. Then: have camerad check each frame's color order, log it and restart the stream (stacks read the same frames)

## D64 · Goto review minors (the Sun check trusts the clock; the slew's path)

Tags: host. Status: partly done. Was row 84 of the old table.

**Item.** Goto review, minor, still open: the Sun check trusts the unit clock (a wrong clock moves the Sun; the mount clock is set from the same phone time, so comparing them proves little); only the end of a slew is Sun-checked, not its path (the mount moves its axes its own way, so the path would need the site and a model of the slew). DONE 2026-12-17: a raw `scope_goto` from any client is refused 207 by the guider itself within 30 degrees of the Sun (shared crate `daemons/sun`); `save_frame` skipping one queued frame only is harmless

**Deferred.** 2026-12-16

**Why.** Narrow; a manual move (`scope_move`, `scope_speed_move`) is the user's own and unchecked

**Picked up in.** Before any daytime use, the path check

## D67 · A velocity path for an open mount firmware

Tags: blocked. Status: open. Was row 88 of the old table.

**Item.** A velocity path for an open mount firmware (counts per second, a firmware watchdog, a table mode) behind the same methods

**Deferred.** 2026-12-17

**Why.** That firmware is not public and its protocol is not in `docs/`

**Picked up in.** When the firmware and its protocol document are public

## D70 · EQ mode: no meridian flip under the hand-over

Tags: night. Status: open. Was row 91 of the old table.

**Item.** EQ mode: no meridian flip under the hand-over. 2026-12-20: 11 minutes of tracking across the meridian indoors showed nothing (no flags, no events); a flip, if the mount does one, is further out, and an EQ goto from home turned the RA axle 270 degrees the long way (a later goto went the short way), the reason unknown. The flip is the stock imager's (`MeridianFlip`, settings `merid_*`); with the hand-over on it does not stack, and Freestar has nothing for it

2026-12-26 on the sky (`validation/eq-night-2026-12-26.md`): M45 was tracked and stacked from before the meridian to about 3 hours past it in EQ with no flip, no limit and no events, so west-of-meridian tracking needs none that far.

Tracked about 3 hours past the meridian with no flip, limit or event (above); what happens further out is not known.

**Deferred.** 2026-12-20

**Why.** what the mount does at the meridian (stops tracking, raises a flag, or runs on into the wedge) is unknown, and the recalibration after a flip needs a solve. Until then: keep EQ stacks clear of the meridian, or watch one crossing with the owner present

**Picked up in.** the first EQ night (`validation/night-tests.md`), then a design; blocks long unattended EQ stacks

## D71 · The guider raises no limit alerts

Tags: night. Status: partly done. Was row 92 of the old table.

**Item.** The guider raises no limit alerts. Stock's reads the flags `R` `r` `l` `L` in `:GU#` every few seconds and raises alerts 532, 533, 540 and 541 (`daemons/guider/spec/guider/mount-serial-commands.md` R16)

The alerts for a manual move are built (`daemons/guider/src/limits.rs`, D14 has what is not yet seen). Left: the watcher while nothing is being moved by hand.

**Deferred.** 2026-12-20

**Why.** the meaning of the flags is only inferred; none has been seen

**Picked up in.** log the status letters on the first EQ night, then add the watcher

## D74 · Mosaic v1 differs from stock's (events, live canvas, canvas JPG)

Tags: night, host. Status: partly done. Was row 139 of the old table.

**Item.** Mosaic v1 (a plan of centers, a compositor) is not stock's: no `mosaic_round`/`progress` fields on `Stack` events, no live canvas that grows while it runs, and no JPG of the canvas at stock's size. Picked up when the app is run against it (D105): see what its screen needs.

## D78 · Rust review leftovers (minors, tests, unit timing)

Tags: host. Status: open.

**Item.** The adversarial review of 2026-12-22 (`docs/validation/rust-review-2026-12-22.md`, findings R01 to R26) is fixed. What is left: (1) CLOSED 2026-12-22: stock saves no stack either when a continuous capture ends by itself (`validation/night-2026-12-22.md`). (2) `write_master` labels a master 0.0 C when the sensor temperature cannot be read: DECIDED 2026-12-22 by the owner to stay as it is (stock's file name needs a number). (3) Measured 2026-12-22 on release 821, an identity stack of 1 s frames: 8.6 s from one frame to the next, the worker thread busy the whole time (25.5 s of CPU in 26 s), while the `stack` stage metric is 1.8 s per frame and `capture` 0.04 s. Attributed 2026-12-22 by the unit's traces (release 827, `save_sub` and `preview` spans, 8 frames): of 8.6 s, `preview` 6.4 s, `stack` 1.96 s, `save_sub` 0.10 s, `capture` 0.02 s. The preview is the full-size picture made after each stacked frame (stack copy and finish, gradient removal when on, sharpen, 12 MB file), on the same thread as the stacking; which part of it costs most is not measured. Done 2026-12-22: when it takes longer than the exposure leaves, it is made behind the stack and skipped while one is being made. On the unit (release 829), 20 identity frames of 1 s: 2.1 to 2.4 s apart after the first (8.9 s, start and first picture), a new picture about every 8 s (6 in 50 s), available memory 1592 MB before and 1394 MB at the lowest. Hardware: the RV1126 has no GPU; the RGA scales and blends but cannot deconvolve, the ISP sharpens only the live path, and the NPU needs Rockchip's closed runtime; a NEON (likely integer) blur is one way to make the render itself cheaper. Timed on the unit 2026-12-22 (a one-off binary, synthetic 1920x1080 picture, stock idle): sharpen 5.85 s, gradient removal 0.82 s, preview file write 0.36 s; `save_stack` of a 5-frame stack 7.24 s; a stop 12.95 s (it waits for the frame in progress first; the rest of the difference is not explained). So sharpening is most of the picture and of the save. It runs on one of four cores: splitting its blur rows across the cores (`std::thread::scope`, same arithmetic, so the same output) is the cheapest thing to try before NEON. Done the same day (blur only, one thread per available core, so a chip with more cores uses them): on the unit the same output bits on one core and on four, sharpen 6.17 s to 3.06 s, `save_stack` 7.24 s to 4.54 s, stop 12.95 s to 10.25 s (benchmark binary). In release 833 on the unit, 20 identity frames of 1 s: preview spans 3.4 to 3.5 s (6.4 s before), 10 pictures in 49 s (6 in 50 s), frames 1.9 to 2.5 s apart (first 5.1 s), available memory 1394 MB at the lowest. Two times, not four. Then measured why: a column pass cost almost three times a row pass (197 against 71 ms on one core) because it went over each output row once a tap; copying memory runs at 818 MB/s on one core and 1212 MB/s on four; a new 8 MB buffer each pass is 2025 page faults (17 ms); about 1.8 of the 3.06 s was single-core loops outside the blur. Fixed the same day: those loops run on every core, the buffers are made once, the column pass writes each row once (padding its scratch rows at widths near a multiple of 1024, where nine rows would share a cache set; 2048 ran 2.5 times slower unpadded). Same output bits; sharpen 1.88 s on four cores, 5.65 s on one (benchmark binary, not yet in a release). Left: the two medians (0.24 s, one core) and the memory bandwidth; NEON after that if it is still wanted. (4) The interleavings of R07 and R09 cannot be tested beyond the property tests that exist.

**2026-12-28, on the unit** (20 identity frames of 1 s, wheel closed, gradient removal off). Release 1015 had lost the gains: preview 5.4 to 6.1 s,
stack step about 3.0 s, frames 3.0 s apart, `save_stack` 12.8 s, stop 15.1 s. Sharpening alone had grown from 1.85 s to 3.5 s (the halo, near-star
and sky passes of 2026-12-24 and 25 ran on one core), and the per-frame sky matching added 0.42 s. Both fixed with the same output bits (release
1018): preview 4.5 to 5.2 s, stack step about 2.55 s, frames 2.9 s apart, save 11.9 s, stop 13.2 s. Then the `.jpg` and thumbnail, 5 to 7 s of
that save, were given one stretch for both, a thread a plane, same bytes out (release 1021): save 6.4 s, stop 6.5 s, both pictures written within
2 s of the `.fit`. Left: the stack step (2.55 s; 1.96 s in release 833, not broken down), the preview (drawn while the next frame is stacked) and
the two medians.

**Deferred.** 2026-12-22

**Why.** (3) the unit.

**Picked up in.** a trace of the stack step on the unit (3).

## D80 · The first slew after a reboot stops about 6 degrees short (the solve recovers it)

Tags: night. Status: partly done.

**Item.** On release 840 the first goto after a reboot ended `solve failed` in 26 s; afterwards tracking was off and the mount reported a position about an hour of right ascension and several degrees from the target. The same goto again succeeded (first solve 23 s). The unit's logs show the slew polled for about 8 s and no sync; they do not say why the mount was elsewhere (`validation/night-2026-12-22.md`). Not seen on the reboots before it that night (837, 839).

Followed up the same night with three reboots: the first slew after a boot ends about 6 degrees short every time it was read, and the mount's own status then says no goto is running (`nNZ0` on release 846; on 844 it was called done in a state ending in 5 without `N`, which 846 no longer accepts, as stock does not). The front's solve, sync and second goto then land exactly. With tracking on at that first solve (846) it solved. A goto from park without a reboot lands on target, so it follows a boot. Left: why the mount stops short (stock would report this goto failed, its watcher requiring 0.1 degree).

Night 2026-12-23, the mount polled every second through the first slew after a boot (release 863): the reported altitude climbs from the closed-arm value, backs off and stops, and as the slew ends the reported position jumps to a much higher altitude at the same azimuth (equatorial coordinates appear then). The second slew goes to the target from there. So the first slew runs from a reported position that is not where the arm is; why is not known.

A slew from the closed arm without a reboot (release 871) ran straight to the target: it is the boot, not the closed arm.

2026-12-26: the first goto after each of two reboots (the updater, mount at home, EQ) completed and was on target.

2026-12-27, build 972, EQ: the first goto after a reboot slewed 43 s, its first solve failed, the second solved and synced, the small goto after it took 1.5 s, and the solve after that failed: the goto ended 251 (the first tile of an M38 mosaic; the other seven were fine). Two earlier first gotos that night were on target. `stackd` did not say why a `solve_frame` failed; it now logs the reason and the star count, so the next one can be read.

2026-12-30, build 37, EQ: the first goto after the reboot slewed 48 s; its solve failed (`too_few_matches`, 8 stars); the second solved, synced and the goto from there took 1.0 s, so this time the slew was close and the first solve frame was the bad part. The guider logged no end for the first slew: its unit allows 40 journal lines in 30 s and the successful polls used them (`Suppressed 78 messages`). Those polls are no longer logged; read the slew's `done after ... status` line after the next reboot. Next reboot (build 38): the slew ended after 48 s with status `NhXG1`, the first solve worked and the correction took 1.0 s. Not seen on any EQ boot since 2026-12-26; the reads that showed it were not repeated in alt-az, which is what is left to try.

Later that night: found for that case. astrometry.net did not match the 14 or 15 stars the extractor kept on a sparse, sharp field (not tied to the reboot); the fallback now retries with the stars the opening step drops (977, three gotos in a row good). Left: release 840's case also had the mount reporting a place an hour of RA away, which this does not explain.

**Deferred.** 2026-12-22

**Why.** seen once; needs the mount's position logged through a first goto

**Picked up in.** the next reboot under stars: read the mount after the slew and before the solve, in `daemons/front/src/goto.rs`

Once on build 0.5.0-37 (2026-12-31, wedge, arm opened, goto by `scope_goto`): the first slew after a boot ended 0.6 deg from the target and the next
0.75 deg, both unsynced. Not the 6 degrees. One trial; the row stays until it is seen again or not over more boots.


## D83 · Tracking drifts on some fields

Tags: night. Status: open.

**Item.** On the M35 field a stack began with stars drifting about 20 pixels per 10 s frame, mostly along altitude, for two minutes; later readings were 2 to 6 pixels (one 26). The Double Cluster field, minutes apart, was 0 to 2 (release 863, `validation/night-2026-12-22.md`). The tracking is the mount firmware's; whether stock shows the same is not known.

Again the same night: M81 0 to 1 pixel per 10 s over three minutes; M35 2 to 5 pixels and then, within the same three minutes, 20 to 36 pixels, in azimuth, with the stars visibly drawn out and no command sent to the guider.

**Deferred.** 2026-12-23

**Why.** seen on one field on one night

**Picked up in.** a night with a stock boot: the same field, the drift between sub-frames compared

Measured 2026-12-23 (`docs/validation/night-2026-12-22.md`): on M35 a smooth swing of period 12 to 14 minutes, on M81 a steady 0.2 px/s. Next: the same field twice an hour apart, and the stock imager on the same field, to tell the drive from ours.

2026-12-30, EQ on an aligned wedge (`docs/validation/night-2026-12-30.md`): 10 s frames of an M45 mosaic trailed 15 to 30" off and on, in changing directions, with little net drift. A 10 minute stack on the same field right after (55 frames) did not show it again (3.4 half-resolution pixels at most).

2026-12-31, wedge: four fields (M35, the Double Cluster, M45, M37), 15 solves over 4.7 min each: at most 10 arcsec per 10 s. Not reproduced.


## D86 · Signed update packages from the prebuilt-image build

Tags: host, owner. Status: open.

**Item.** The prebuilt images cannot be updated with `freestar install` by the person who downloads them.

**Deferred.** 2026-12-24

**Why.** a tryer's image trusts only the owner's release key, so they cannot sign updates; CI could publish signed packages, but the private key would have to be a GitHub secret

**Picked up in.** `.github/workflows/images.yml`, once someone besides the owner runs a prebuilt build (design `superpowers/specs/2026-12-24-ci-images-design.md`)

## D87 · Calibration frames: the app's screen, a picture with a flat, the automatic run

Tags: indoors, owner. Status: partly done.

**Item.** Darks, bias, flats and the hot-pixel map are built and run on a unit, through the front too (`docs/validation/calib-frames-on-unit.md`). Left:
- The calibration screen in the app.
- A stacked picture with a flat: it needs a light panel for the flat, then works indoors on replayed frames (`docs/validation/replay-on-unit.md`).
- The app's automatic `start_create_calib_frame` (no `type`) makes only a flat for the filter in place. A sequence run by the front (close the wheel, bias, open it, flat) would make both from one press; stock's automatic kind is not known.
- Stock's `start_exposure` frame types beyond a single saved frame.
- A dark master is a median; stock's looks like a mean.

**Deferred.** 2026-12-12

**Why.** What the app shows during an automatic run has not been recorded.

**Picked up in.** an app run of the calibration screen first (`superpowers/specs/2026-12-24-calib-frames-design.md`).

## D90 · A plan cut off by a front restart: its stack ends itself, not yet seen with a real plan

Tags: night. Status: partly done.

Not possible indoors (2027-01-01): a plan stacks only after its goto is confirmed by a plate solve.

**Done, host-tested (2026-12-27).** A plan gives each stack `until` (a minute past its window, stacking time or dawn) and `freestar-stackd` saves and ends the stack then. Seen on the unit indoors (release 1000): a stack given `until`, sent straight to `stackd`, ended and saved by itself about 13 s later (frames of about 3.5 s, then the save). **Left:** a real plan cut off by a front restart. The arm still stays where it is.

**Item.** A front restart (a crash, or `handover.sh record on|off`) ends a running plan without a word, and `freestar-stackd` stacks on past the item's window and past dawn. First step: the front gives the stack daemon an end time (the window's end or dawn) when it starts the stack, and the stack daemon stops itself. This does not park the arm; that waits on the sequencer moving out of the front.

A plan does not survive a front restart: resuming it would need the plan, its start day and the stack state saved (from D65).

**Deferred.** 2026-12-26

**Why.** found by reading, in the architectural review (A2); no code was changed in that review

**Picked up in.** `daemons/front/src/plan.rs` and `daemons/imaging/src/stackd.rs`; host tests, then seen on the unit indoors. Evidence: `docs/validation/architecture-review-2026-12-25.md` (A2).

## D92 · A dither step once moved the mount 4.4 degrees in RA

Tags: night. Status: partly done.

**Item.** On the wedge, the first dither step of a stack asked `scope_fine_move` for speed -7.29, 8.20 (1 s); Dec moved 135" as asked, RA 15930". The later steps and direct calls after another goto were normal. A guess, not shown: the `:Rvr` rate did not take and the timed move ran at the last slew's speed.

Later that night: 16 goto-then-move trials and a 45-minute dithered stack on build 965, which ends the dithering on a stray, showed no repeat.

2026-12-30: the mount ignores a new rate while a timed move is running, and the next `:MT` runs at the old rate (`../validation/guider-on-unit.md`). That fits the size of the stray. What was running that night is not known: the guider's requests in the ten minutes before show no timed or speed move, and the serial bytes are not logged. Read in the code, not tried: `scope_axis_rate` (`axis.rs`) re-sends rate and move while running, so a changed rate would not take until the axis is stopped; the joystick sends the same shape, as stock does.

A lead, not tried: 8.5 minutes before the stray, opening the arm sent `:R9#` `:Mn#` `:Q#` (`scope_move_to_horizon`); then came three gotos, and the stray step held the first `:Rvr` since. Mount firmware 2.3.9 (`:GV#`). Try `:R9#` then a slow `:Rvr` and `:MT` on the base, with and without the move and stop between, and after a goto. Tried the same day, base, no move between: `:R9#`, 1 s, `:Rvr4#` `:MTe01#` moved 66", so `:R9#` alone does not block the next rate. Nor after the arm actually opened (`:R9#` `:Mn#` `:Q#`): the first `:Rvr4#` on the base moved 63" in 1 s. Left of that night's sequence: the gotos (needs the sky), and tracking on. Then, with a goto indoors (`../validation/guider-on-unit.md`): after opening the arm and a goto, a bare `:MT` moved the base 4.34 degrees, and a rate command split by a 150 ms pause is dropped. So one lost `:Rvr` explains the size of the stray; why it was lost that night is not known (the guider writes each command in one write). Guard built and seen on the unit (2026-12-30): the guider sends `:Rvr1.00#` `:Rvd1.00#` once the opened arm is idle. Not covered: an aborted opening, and the other top-rate users (joystick level 1, `scope_move_left_by_angle`, `scope_move`). Gotos still slew fast with it.

**Deferred.** 2026-12-26

**Why.** seen once; not reproduced that night

**Picked up in.** `daemons/guider/src/methods.rs` (`scope_fine_move`) with a serial trace of a stack's first step on the unit; the front could also stop dithering when a step moves far more than asked. Evidence: `docs/validation/eq-night-2026-12-26.md`.

2026-12-31, wedge: a 20-minute stack through the front (NGC 2841), 108 frames, none dropped, 10 dither steps all reported as asked; no jump, and the mount did not stall after the goto (D104).


## D94 · Star autofocus gives up on sparse fields (NGC 2903, M 97)

Tags: night, host. Status: partly done.

**Item.** In a view plan with autofocus on, the sweep ended `no star is detected` on NGC 2903 and on M97: fewer than 3 positions had the 5 measurable stars `focus::measure` asks for. The focus stayed where it was, and NGC 2903 then stacked 157 frames with none dropped.

2026-12-30: stars per short position, by field: NGC 2903 1 to 4, M42 2 to 4, M51 0 to 4, M101 3 to 4, M3 3, M74 1 to 4, M97 3 to 4. A nebula (M42) is short too, so it is not only galaxy fields.

2026-12-31: a sweep that finds too few stars, or has no minimum with positions skipped, is now repeated with 2 s frames (host-tested). On the unit one sweep on M 97 ended `no_minimum` with 5 positions skipped before the second half of the change; after it, six sweeps (M 97, M 109, NGC 3184, NGC 2841) completed on the first pass, so the repeat has not been seen there.

**Deferred.** 2026-12-27

**Why.** harmless that night; how many stars each position had is not logged, and what stock does on the same fields is not known

**Picked up in.** `daemons/imaging/src/focus.rs` (`measure`, `MIN_STARS`) and the sweep's exposure in `stackd.rs`: log the star count per position first. Evidence: `docs/validation/eq-night-2026-12-26.md`.

## D99 · A USB-C Ethernet adapter (the app's Interface mode: Ethernet, `typec_mode`)

Tags: indoors, host. Status: partly done.

**Item.** The app's "Interface mode" switch (Transfer or Ethernet) puts the unit on a wired network through a USB-C Ethernet adapter with its own power. Under Freestar it does nothing: the switch sends `set_setting {"typec_mode": "net"}`, which goes to the stock imager, and the port never becomes a USB host. Three parts: (1) the kernel: stock 10.03's kernel forces the port's controller to host (`dwc3 ...: Force mode: HOST`); the kernel built from public source has no such step, and a write of `host` to the controller's debugfs `mode` changes nothing there; (2) a daemon that owns `typec_mode` (get and set, applied at boot) and takes the file-transfer gadget away while the port is a host; (3) nothing for the address: `dhcpcd` takes the new interface by itself on stock, and Freestar runs it the same way.

2027-01-01: the kernel is already dual-role; the role request is dropped by its runtime path (`docs/validation/usb-ethernet.md`). So part (1)
was a small change there: patch 0006, installed, and the port becomes a host and back. Open: no device enumerates on the owner's
powered hub (`docs/validation/usb-ethernet.md`), and a runtime switch must also turn off the PHY's ID pull-up. A plain adapter works by hand: charger boost, ID pull-up off,
host, USB2 LPM off; it got a lease. Left: do those in the kernel or `freestar-system`, with `arp_ignore=1` and `arp_announce=2` so Wi-Fi keeps its address
(seen), and a general way to turn USB2 LPM off (the runtime quirk names one adapter). The powered hub still shows nothing. Part (2), the setting, waits on that.

**Deferred.** 2026-12-28

**Why.** found on a contributor's units while looking for a way round a poor Wi-Fi link; it needs a change to the kernel build

**Picked up in.** the dwc3 role code of the kernel build (`tools/kernel/`) or a device-tree choice, then `daemons/system` for the setting. Evidence and the working case on stock: `docs/validation/usb-ethernet.md`.

2027-01-01: built as `freestar-usbnet`, the front's routing and kernel patch 0007 (design, part 2). The app's switch works with a plain adapter (release 0.5.0-74).
A reboot keeps it, and the unit charges in Ethernet mode. Left: USB file transfer after a round trip, a low-battery cut-off.

## D100 · App checks under the hand-over: photo, recording and zoom on the newer video path, the focus box, the stack sliders

Tags: day, night, owner. Status: open.

**Item.** Run from the app with the hand-over on and look: a photo, a recording and zoom in the views that are now hardware-encoded video, the autofocus focus box (it was drawn in the upper left corner in 2026-12-18's comparisons), and the stacked picture's sliders.

A photo and a video in Scenery were checked from the app on release 897 (`validation/app-tour-on-unit.md`).

**Deferred.** 2026-12-29

**Why.** stage 4 closed on the plan's proofs; these go past them

**Picked up in.** an app session with the owner; the sliders need a clear night.

## D102 · freestar-optics: boot wheel race

Tags: indoors. Status: partly done.

**Deferred.** 2026-12-29

**Why.** Each is narrow and none moves a motor out of its travel. Left for after the first run on a unit.

- At boot and hand-over on, stock and `freestar-opticsd` may both drive the wheel to 1 at about the same time.

Fixed 2027-01-01: the motor lines are dropped by `ExecStopPost` after a daemon that died in a drive, and a restart during darks leaves the
wheel closed. A focuser move stopped before its first counted step keeps the old direction, so the backlash is taken up again
(host-tested; no backlash is set on the S50 seen).

**Picked up in.** `daemons/optics`.

## D104 · The mount stood still after a goto

Tags: night. Status: open.

**Item.** 2026-12-30, build 38, EQ, a view plan: the goto to M97 ended normally, the solve synced and a 1 s goto followed, then the autofocus ran. The stack's first frames, from about a minute after that goto, show the stars moving at the sky's full rate: the mount was not following. From the ninth frame (about two minutes after the goto) it tracked and stayed on. No request between changed the tracking state, and no other item of the night did this (M74, M76, M45 and M35 tracked from their first frame).

2027-01-01: the quality gate now keeps such frames out of the stack (D06, seen on the unit); why the mount stood still is still not known.

**Deferred.** 2026-12-30

**Why.** seen once; the cause is not known (tracking off, or an axis that did not move)

**Picked up in.** `daemons/guider`: log the mount's status letters when a goto ends and a little after; a stack's start could check that the mount reports tracking. Frames to look at: the unit's `MyWorks/M97_sub`.

## D105 · A mosaic and a view plan from the app's screens

Tags: night, owner. Status: open.

**Item.** Stage 5 closed with view plans and a mosaic seen on the sky only when a test client sent what the app sends. The app's plan screen and mosaic
screen have not driven them under the hand-over, so its requests and what it shows of the progress are unchecked.

Also unchecked: the app connected through an hours-long run (from D10), and our `Target complete` and `ViewPlan complete` event names, which are guesses (from D65).

**Deferred.** 2026-12-31

**Why.** needs the owner, the app and the sky

**Picked up in.** a night with the app: make a short plan and a small mosaic from its screens, the session recorder on (`handover.sh record on`), and
compare with `docs/validation/night-2026-12-30.md`.


## D107 · Alpaca server: minor review findings left (hung guider, dying daemon, Unpark near the Sun)

Tags: indoors, host. Status: partly done.

**Item.** Left from the review of stage 1 (2026-12-31), none of which moves the mount wrongly:
- A hung guider queues requests, 5 s each.
- A daemon that dies during `MoveAxis` leaves tracking off (the guider ends the rate).
- `Unpark` opens the arm with no Sun check, as the app's does.

Fixed 2027-01-01 (host-tested): a failed or aborted synchronous slew is an error, `Unpark` after `Park` waits, `Tracking` reads true during a
goto, idle connections no longer lock out a new one, and a read is asked again after a guider restart. Also: a switch set since start is not undone by the take-over of stock's; `handover.sh on`
starts a `freestar-alpaca` that is not up; pulses the same way add up to at most 99 s of movement, and a failed write leaves no motor marked
as moving.

**Picked up in** stage 2 of the Alpaca plan, or with ConformU's findings. **Evidence:** `daemons/alpaca/`, `daemons/guider/src/pulse.rs`.

## D108 · Alpaca stage 1: the checks not yet made

Tags: indoors, night, owner. Status: open.

**Item.** Stellarium (the owner drives it), ConformU indoors (it slews; a download to agree first), and under stars the smallest pulse the
optics see and the backlash in each direction (100, 500, 2000 ms), and alt-az, including the direction of `MoveAxis` on the primary axis (fixed and seen on a wedge 2026-12-31; alt-az is unchanged).

**Picked up in** Task 6 of `docs/superpowers/plans/2026-12-31-alpaca-stage1.md`. **Evidence:** `docs/validation/alpaca-on-unit.md`.

## D109 · Alpaca camera: known limits

Tags: indoors, host. Status: partly done.

**Item.** From the stage 2 review: an app batch answered busy gets separate replies, not an array (as the goto busy answer does); 16
connections in all may be short for several clients on five devices.

Fixed 2027-01-01 (host-tested): no exposure starts while the app's stack start, goto, polar alignment or plan runs (`hold`); the app's
wheel and focuser moves are answered busy during an exposure; a silent stock imager is named as the imager. Seen on the unit:
`docs/validation/alpaca-on-unit.md`.

**Picked up in** `daemons/alpaca/src/camera.rs` and `daemons/front/src/backend.rs`. **Evidence:** reading the code. The doubled exposure time first listed here was wrong: on the unit (2026-12-31) an exposure takes its time
plus about 1.5 s.

## D110 · Declination play of about 15 arcmin: take-up built and off, amount not yet measured on the sky

Tags: night. Status: partly done.

**Item.** Seen 2026-12-31 through Alpaca on a wedge: 3 arcmin steps stop moving the field for several steps. Dithering in declination cannot work like this; dithering in RA only may. Not compared with stock, not tried with the tube balanced the other way.

Measured again 2026-12-31 with fine moves and a solve after each 3 arcmin step: after a reversal the field moves less than a step at first and then
not at all for three to four steps, about 14 arcmin lost, both ways.

After the owner tightened a loose declination axis the same night, the same test lost about 16 arcmin after a reversal: no better.

2027-01-01, two more fields (the Double Cluster, NGC 2841), 3 arcmin steps: after a reversal the first step moved part way (1.4 to 2.4 arcmin), the next three to five did not move at all, and about 15 to 17 arcmin were lost in all. The same at three pointings, so a fixed take-up after a reversal looks possible.

2027-01-01, indoors: the mount has its own take-up. The stock imager sends `scope_fine_move` with `backlash_comp: true`, the guider
then moves with `:MTD`, and ours now does too. The app reads the amount with `:GBC#` and writes it with `:SBC<arcsec>#` (0 to 7200) through
`scope_send_cmd`, which our guider does not answer (103). On the unit `:GBC#` answers empty, and `:MTDn03`/`:MTDs03` after a reversal took
the same 3 s and the same distance as `:MT`, so nothing is stored. Then, with the owner's agreement, `:SBC900#` was written: no reply, `:GBC#`
still empty, and `:MTD` still the same time and distance after reversals, at 6x and 1x. **The S50's mount (`:GV#` 2.3.9) does not take the
setting**, so a take-up has to be the guider's own.

Built 2027-01-01, host-tested: `dec_takeup_arcmin` in `guider.json` (default none) runs extra declination movement before a fine move that
reverses it. On the unit, indoors, set to 15: `:Rvd5.98# :MTs10#` went out before the reversing move, which took 14.2 s against 3.5 s.
Left: a clear night to find the amount (start at 12, below the 15 to 17 measured, so it does not overshoot), and whether the
imager waits long enough for the longer move. Pulses (Alpaca) are not covered.

**Picked up in** `daemons/guider` (`dec_takeup_arcmin`, and pulses) or in client settings. **Evidence:** `docs/validation/alpaca-on-unit.md`.
