# Deferred work: notes

The evidence and history behind each open row of [`deferred.md`](deferred.md), under the same id. Added to as the work goes; a closed item's notes are deleted (git keeps them).

## D06 · Frame quality gate: tune the thresholds on the sky

Tags: night. Status: partly done. Was row 25 of the old table.

**Item.** Frame quality gate: the thresholds (a frame is poor under 0.5 of the median star count, or over 1.3 times the median star width or elongation, after 5 frames; the width figure was tuned on the sky 2026-12-20, the elongation figure has not been seen against real trailing) and the gate costs a second star extraction per frame. BUILT 2026-12-20 (design `superpowers/specs/2026-12-20-frame-quality-gate-design.md`), SEEN ON THE SKY 2026-12-20 (`validation/night-2026-12-20.md`): +200 steps of defocus dropped 2 frames at 1.5, +500 dropped 4 in a row, both `poor_quality`, and the flags decided what was saved. Stock has no `set_stack_setting` (103); the two flags are read from `get_setting`'s `stack` block when a stack starts, so changing them mid-stack applies to the next stack

Night 2026-12-22: with deliberate nudges, no nudged frame was rejected (stars seen twice, up to 40 arcseconds), and a stack that began drifting took its trails as the baseline (`validation/night-2026-12-22.md`). The thresholds are relative, so neither is a tuning matter: a jump shows as two stars rather than a long one, and needs a measure of its own.

2026-12-30: a stack of M97 began with the mount still (D104); the first eight frames, streaks 7 to 9 times longer than wide, went in during the warm-up and every star of the stack carried a line. Frames over an elongation of 3 are now dropped from the first.

2027-01-01, on the unit: a stack started through the front with tracking off dropped all 9 of its trailed 10 s frames and stacked none; with tracking turned on, the next 11 stacked. **Deferred.** 2026-12-20

**Why.** what stock itself counts as a failed frame is not known, and no poor frame has been seen on the sky

**Picked up in.** a clear night: stack through a passing cloud or a tracking slip, read the drops and the saved sub-frames, tune the three numbers; fold the measure into the solve result if the extra extraction shows in the frame time

2027-01-01: the measure for doubled stars is built (`solver/src/extract.rs`, `doubled`; in the gate from the first frame). 189 good saved
frames of seven fields flagged none. To see: a real doubled frame (nudge the mount during a stack) is dropped.

Stock's codes for a frame it does not stack, as a community member reports them (2027-01-01): 263 too few stars, 264 transform failed (stars
found, frame not matched), 530 star trails. The meanings fit what this unit has shown (263 with no stars, `validation/continuous-capture-on-stock.md`;
a 530 "star trails" alert, `validation/night-2026-12-18.md`; 264 and "transform failed" in one run, `validation/night-2026-12-21.md`). We send
263 for every dropped frame. Next: send 264 for a frame that does not solve or match and 530 for a trailed one, after reading how the app shows them.

A community member's hunch (2027-01-01): the quality of the first stacked frame matters a lot to whether a stack fails. It is the alignment
reference and the first five frames pass with nothing to compare with; the unit has shown it twice (2026-12-22, 2026-12-30). To judge it, the
journal (shipped to VictoriaLogs) now has each stack's `first frame:` quality and every drop with the running totals. Look after a few nights:
of the stacks with many drops, how many began poorly. If many, choose the reference from the first few frames instead of the first.

Narrowed the same day: the hunch is about failures with code 264. Here each frame is plate-solved against the catalog by itself, so a poor first
frame cannot make later ones fail to solve (it can still mislead the `off_target` test and the fine alignment). Count `no_match` drops apart from
`poor_quality` ones when judging.

First data point (2027-01-01, M35, passing cloud): first frame 100 stars, width 1.36, elongation 1.18; 46 stacked, 11 dropped in bursts,
all `poor_quality`, no `no_match`.

2027-01-02, second data point: M37, first frame 55 stars, width 1.34, elongation 1.16; 245 stacked, 0 dropped in 45 minutes.

## D08 · Photometry screen: no daemon handles its nine methods

Tags: night, owner. Status: open. Was row 27 of the old table.

**Item.** Photometry, the app's third star-mode screen (with Continuous capture and Live): no Freestar daemon handles its nine methods (`check_photometry`, `set_photometry`, `get_photometry_plot`, `_result`, `_result_json`, `_stars`, `_wcs`, `get_saved_photometry_stars`), so under the hand-over they go to the stock imager, which has no camera and no stack. Tried in the app 2026-12-20 with the session recorder on (recording deleted): the screen showed a preview (served by us) and a record button that did nothing; the only photometry request the app sent was `check_photometry`, and the stock imager answered 318 `device not connected` (twice), after which the app asked for nothing more. The spec card says `check_photometry` starts a star-view stage (stage 5) at a 2 s exposure, with optional `magV` (limit magnitude, 13.0) and `offsetDeg` (2.5); what the record button sends after a good answer is unknown. The album root holds a `photometry.json` on stock

**Deferred.** 2026-12-20

**Why.** DEFERRED 2026-12-20: the owner does not use Photometry, so it stays unbuilt

**Picked up in.** if anyone needs it: first record the screen's calls after a good `check_photometry` answer on a stock boot (hand-over off), then design it; it needs the solver and a star catalog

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

**Why.** Traces: DONE 2026-12-17, host-tested and SEEN ON THE UNIT 2026-12-17 (release 588, the owner's Tempo over plain `http://host:4318`; spans for camerad `stream` (exposure, gain, frames), guider `request` (method, code) and stackd `frame`/`capture`/`solve`/`stack` reached it; the exporter is http only, so a Tempo behind https needs its plain OTLP port), for `freestar-camerad` (one span for each capture and each stream, with its settings and frame count) and the guider (one span for each request: the method from a fixed list, else `other`, the reply code, never parameters or replies); each takes `--otlp URL`, from `camerad.env` or `guider.env` under `/home/pi/freestar` (stackd already had them). NOT done for the front: a request goes out on one thread and its reply comes back on another, so a span has to be kept with the request's in-flight record in the core of the relay, a change that is not worth the risk until a latency question needs it; log shipping from journald to VictoriaLogs (needs a forwarder; the second VictoriaLogs datasource points at `localhost:9428` and is refused); (the IMU temperature is a metric since 2026-12-13, `freestar_sensor_temperature_celsius`); guider, front and updater metrics; TLS and authentication on the metrics port. The review minors of 2026-12-12 were fixed 2027-01-01 (host-tested).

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

2027-01-01, EQ, after that evening's updater reboot: the first slew (Alpaca, no solve) landed 36 arcmin off, the mount model's usual error without
a sync; no 6 degree stop. Alt-az still to check.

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

## D105 · A mosaic and a view plan from the app's screens

Tags: night, owner. Status: open.

**Item.** Stage 5 closed with view plans and a mosaic seen on the sky only when a test client sent what the app sends. The app's plan screen and mosaic
screen have not driven them under the hand-over, so its requests and what it shows of the progress are unchecked.

Also unchecked: the app connected through an hours-long run (from D10), and our `Target complete` and `ViewPlan complete` event names, which are guesses (from D65).

**Deferred.** 2026-12-31

**Why.** needs the owner, the app and the sky

Also from D74 (folded in 2027-01-02): mosaic v1 (a plan of centers and a compositor) is not stock's. It sends no `mosaic_round`/`progress`
fields on `Stack` events, has no live canvas that grows while it runs, and writes no JPG of the canvas at stock's size; see what the app's
screen needs.

**Picked up in.** a night with the app: make a short plan and a small mosaic from its screens, the session recorder on (`handover.sh record on`), and
compare with `docs/validation/night-2026-12-30.md`.


## D108 · Alpaca stage 1: the checks not yet made

Tags: night, owner. Status: partly done.

**Item.** Under stars: the goto and sync offsets and pulse readings ConformU flagged, the smallest pulse the
optics see and the backlash in each direction (100, 500, 2000 ms), and alt-az, including the direction of `MoveAxis` on the primary axis (fixed and seen on a wedge 2026-12-31; alt-az is unchanged).

**Picked up in** Task 6 of `docs/superpowers/plans/2026-12-31-alpaca-stage1.md`. **Evidence:** `docs/validation/alpaca-on-unit.md`.

2027-01-01: ConformU 4.5.3 run on all five devices, no errors; findings fixed or recorded in `docs/validation/alpaca-on-unit.md`.

2027-01-01: Stellarium 26.4 slewed the scope indoors and the reticle followed (`../validation/alpaca-on-unit.md`). Its sync and stop were not tried; do them under stars.

2027-01-01, under the sky: Stellarium's abort and sync work (same file).

2027-01-01, goto offsets over Alpaca with no solve correction, after an app polar alignment (blind solve of a view frame): 3.2 to 5 arcmin
near the last synced field, 8, 11 and 27 arcmin on fields farther off. ConformU's 14 to 104 arcsec are a different measure (what the mount
reports against what was asked).

2027-01-01, pulses under the sky (same file): RA 2000 ms moves about 14" of 15", both ways, on the first pulse; 500 ms moves; declination
does not move for at least 60" of pulses after a reversal (D110). Goto and sync measured the same night: a sync takes (under 1' at that field), other fields 5' to 39' off by distance
(same file). Left: 100 ms and alt-az.

## D110 · Declination play of about 15 arcmin: take-up built and left off (15 measured, but the play is not always there)

Tags: night, owner. Status: partly done.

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

2027-01-01 evening, on the sky, after an app polar alignment and a reboot, Double Cluster: **the play did not show.** Take-up set to 12: every
reversal moved the field 15 arcmin (12 plus the 3 asked), so it overshot by all of it; the move's reply through the front was also code 103
(`method not found`), seen only on those 14 s moves. Take-up off: a reversal lost about 0.6 arcmin, both with `backlash_comp` true (`:MTD`)
and false (`:MT`). It stays off. What changed is not known (the `:SBC900#` of the same day, the polar alignment, handling). Before closing,
measure on another night; before using a take-up, see why the long move answers 103.

2027-01-02 (after midnight), on the sky, M35, 3' fine moves with a solve after each (take-up off earlier the same night also showed the
play with pulses): the play was back. Over a reversal and eight steps (24' told):

| Take-up | South: lost | South, first three steps | North: lost | North, first step |
|---|---|---|---|---|
| 12' | 2' (first step 1.4', then full) | 1.4', 2.9', 2.8' | not measured (solve failed) | |
| 13.5' | 1.9' | 5.8', 0.0', 1.8' | 1.1' | 1.3' |
| 15' | 0.8' | 7.5', 0.0', 1.3' | none | 2.9' |

So 15' is right going north on a night with play. Going south the first step jumps and the next ones stall, by more with more take-up
(the tube seems to drop across the play under its own weight; not shown). All replies were code 0 (direct to 4400). **Left off**: the
play was absent the evening before, when a take-up overshot by all of itself. A take-up that is safe would need to know whether the play
is there, which nothing on the mount reports.

2027-01-02, indoors: built for the stack dither instead of a fixed take-up: the front checks each declination step against where the stack
daemon finds the next frames and pushes 3' further while the sky has not moved (design `2026-12-22-stack-dither-design.md`). Host-tested.
Left: a clear night with dither on; how often it pushes, and how far the field overshoots. Not covered: gotos and Alpaca pulses.

**Picked up in** `daemons/front` (`dither.rs`), `daemons/guider` (`dec_takeup_arcmin`, and pulses) or in client settings. **Evidence:** `docs/validation/alpaca-on-unit.md`.

## D114 · An upload reported failure while the install went on and succeeded

Tags: indoors. Status: open.

**Item.** 2027-01-02, installing 0.5.0-112 with `make install`: `freestar-upload` printed `copy file`, `write disk` and then `the updater
closed the control connection`, and exited with an error. `freestar install` was still running on the unit; it logged `INSTALL` about a minute
later, installed, rebooted and was confirmed. The releases before it that night installed without this.

**Why it matters.** A reader of the error could start a second install while the first runs.

**Picked up in** `daemons/updater` (`server.rs`, the control connection while `install` runs; the package check took unusually long) or
`os/update/freestar-upload`. Cause not looked into.
