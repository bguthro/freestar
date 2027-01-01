# Deferred work: notes

The evidence and history behind each open row of [`deferred.md`](deferred.md), under the same id. Added to as the work goes; a closed item's notes are deleted (git keeps them).

## D02 · Moon button: the app sends no target, so the front computes the Moon's place (works on the sky; zoom left)

Tags: day, night, owner. Status: partly done. Was row 21 of the old table.

**Item.** Moon mode on the app's own Moon button: the app sends no `target_ra_dec` (seen 2026-12-20), so nothing slews and the video is black. Needs (1) the front to work out the Moon's place itself (topocentric, of date, from the site the guider holds and the clock; my astropy figures agreed with the mount's own conversion), and (2) a correction after the goto, because the mount's pointing was 1.0 degree off in azimuth against the sky (compass not calibrated) and the field is 0.71 x 1.27 degrees: find the disc in a short frame (the Moon is the one bright blob; a plate solve fails 251 in moonlight) and sync or nudge the mount to center it, as stock's `planet_correction` and `scan_planet_tip` probably do. Also: zoom in the Moon view is ignored by the view daemon (`rtsp_roi_index` is scenery only; the app's request is not recorded, so a recording is needed first); the exposure fell from the 3 ms hold to 0.6 ms with the disc in view (why not known); `start_scan_planet` is answered 524

Night 2026-12-22: the recovery ran on the sky and could not work (a 5 s frame the camera does not deliver in a Moon view, at a gain that shows no stars); fixed to 2 s at the star gain. A disc found and centered is still not seen.

Night 2026-12-22, release 854: the button found and centered the disc on the sky (`validation/night-2026-12-22.md`). Left: zoom in the Moon view (needs the app's request recorded), and the minutes the recovery takes when the mount is far out.

**Deferred.** 2026-12-20

**Why.** a feature, not a fix: it needs a design (Moon ephemeris source, disc finder, sync or slew) and a recording of the app's zoom request; the first cut works only with coordinates given to the front

**Picked up in.** the next clear night with the Moon up; design first, then the plan

**More.** **SEEN ON THE SKY 2026-12-21 once the mount's azimuth was set (`:SZ`; see the row on it and `validation/night-2026-12-21.md`).** **BUILT 2026-12-20 (release 701: the front computes the Moon, centers the disc; design `superpowers/specs/2026-12-20-moon-button-design.md`), host-tested on a simulated sky only. NOT SEEN ON THE SKY:** after a reboot the mount's pointing was out by more than 4 degrees (the compass was not calibrated; a grid of 5 ms frames over that area found no disc, and star solves failed in haze and moonlight), so neither the ring search nor the disc finder's thresholds on a real disc have been seen. To prove it: run the app's compass calibration, press Moon, and read `AutoGoto` and the journal (`the Moon's disc was not found` means the search failed). Also open: a star-based sync before the Moon goto for a mount that is far out, and zoom in the Moon view. By day (Moon up and well away from the Sun) the disc search can be tried; the star-field sync needs stars, so night. A sync on a star field after a failed disc search: BUILT 2026-12-21 (design `docs/superpowers/specs/2026-12-21-moon-pointing-recovery-design.md`, owner approved; host-tested on a simulated sky, NOT SEEN ON THE SKY).

## D03 · Guider sets the mount's azimuth at a sync (built, seen once; more nights)

Tags: night. Status: partly done. Was row 22 of the old table.

**Item.** BUILT 2026-12-21 (the guider's `scope_sync` sends `:SZ`, design `superpowers/specs/2026-12-21-guider-azimuth-from-sync-design.md`), host-tested; SEEN ON THE SKY 2026-12-21 (release 769: after a reboot, no hand-sent `:SZ`, the first sync set the azimuth, round stars with tracking on, the Moon button in 25 s); a goto away from the Moon converged in 3 rounds (Alpheratz). Was: PROVED BY HAND 2026-12-21 (`validation/night-2026-12-21.md`: one `:SZ` through the bridge fixed tracking and the Moon button). The guider never sends `:SZ%03d#` (the compass heading) before an alt-az goto (spec R18 step 3), so after every boot the mount's azimuth zero is arbitrary and it tracks the wrong way (stars trail twice as long with tracking on, 2026-12-21). Under stock the step is skipped while `compass_sensor.cali` reads 1, which it did after two calibrations, so stock is affected the same way; a star goto's sync hides the error near its target. A fix would take the azimuth from a plate solve of the first star goto (the compass stayed at `cali` 1 after four calibrations), or read the heading from the stock imager (`get_device_state`) and send `:SZ` once per boot and after a base move, whether or not `cali` is 0; needs a design (what `:SZ` does to the mount, what to do when the heading is uncalibrated) and a night to prove (tracking trails, Moon place)

Night 2026-12-22: after several reboots the first solve and sync gave tracking with round stars in 10 s frames; no hand-sent `:SZ`.

**Deferred.** 2026-12-21

**Why.** what `:SZ` does on the mount and what clears `cali` on this firmware are not known

**Picked up in.** brainstorm and design first; prove with `validation/night-2026-12-21.md` (tracking test)

## D04 · Moon button and the compass: out-of-level scope, calibration lost after reboots

Tags: night, owner. Status: open. Was row 23 of the old table.

**Item.** Moon button and compass: 2026-12-21 the Moon button failed three times under Freestar and once under stock (disc not found); the scope was 2.8 degrees out of level, the compass calibration was lost or not applied after reboots, and the mount's azimuth looked about opposite to the real heading. What sets the mount's azimuth after a boot is not known (the imager only reports the heading in v3.2.0). The camera also went dark after a stock/Freestar switch (cause not found)

**Deferred.** 2026-12-21

**Why.** needs the owner outside to level and calibrate

**Picked up in.** a clear night, scope level, compass calibrated; order in `validation/night-2026-12-21.md`

## D05 · Stock imager crashes (the 12-20 crash not reproduced; get_focuser_caps refused)

Tags: indoors. Status: partly done. Was row 24 of the old table.

**Item.** Stock `zwoair_imager` crashed once (null function pointer, kernel `unhandled page fault ... PC null`) at 20:33:21 on 2026-12-20 under the hand-over, while the app was active and I polled `scope_is_moving`; it restarted by itself in about 12 s

**Deferred.** 2026-12-20

**Why.** not reproduced; the request that did it is not known (the session recorder was off). A DIFFERENT, REPRODUCIBLE STOCK CRASH FOUND 2026-12-21 (release 714, indoors, hand-over on): `get_focuser_caps` (no params or `{}`) through the front kills the camera-less stock imager every time (5 of 5 calls, with and without a view running): its log ends `handle_cli_input_event ... get_focuser_caps`, then `caught signal 6 (Aborted)` 0.2 s later (a C++ exception, `std::logic_error`, is in the minidump), and stock restarts in about 12 s. It is not the 12-20 crash (that was a null-pointer SIGSEGV; the app has no sender for `get_focuser_caps`, `research/command-usage.md`), and the 12-20 crash is still NOT reproduced. The sweep called all 90 read-only methods that reach stock (`get_*`, `scope_get_*`, `pi_get_*`, `scope_is_*`, `is_*`, each with no params and `{}`, no view and a scenery view) and only this one crashed; `start_scan_planet` in a view answers 524 without a crash. Stock writes `/tmp/zwo/log/crash_imager_<time>/` (a minidump, its manifest and a copy of `log_imager.txt`, whose last lines show the request) on every crash, in RAM, so it is lost at reboot. DONE 2026-12-21 (release 717, SEEN): viewd answered `get_focuser_caps` with 207 under the hand-over (route `view`; replaced the same day by a front refusal in both modes) (four calls, stock unchanged). A stock boot the same day showed it aborts stock WITH the real camera too (`validation/stock-baseline-2026-12-21.md`), so the request is broken in stock itself, not a camera-less problem: with the hand-over off it still reaches stock (see the next rows); stock's real reply needs a stock boot with the camera. Also in source: `freestar-keep-crashes.timer` copies each stock crash report to p5 (`/home/pi/freestar/crashes/`), so the next crash survives a reboot or an install (release 717; seen on a made-up report only, a real crash is still to be seen). SWEEPS 2026-12-21 (release 719, indoors, owner allowed the mount to move): 45 safe methods (the `stop_*`, `can_*`, `check_*`, `list_*` and read-like ones) and 8 motion methods (`start_auto_goto`, `start_auto_goto_pixel`, `start_scope_move_round`, `start_smart_follow`, `start_track_object`, `start_scan_planet`, `start_polar_align`, `move_focuser`, with their stops), each with no params and with `{}`: no crash (stock pid unchanged, no crash report), every start was refused with an error code, the mount did not move (RA drifts at the sidereal rate while parked, Dec unchanged), wheel as before. NOT swept, on purpose: every setter and starter with real params, `open_camera`/`close_camera`, compass and G-sensor calibration (they would overwrite the owner's), `scope_sync_planet`, `mount_repower`, wheel moves, Wi-Fi (`pi_station_*`, `pi_set_ap`), reset/clear/delete/remove, `popen`, `trigger_test_crash`; those need a stock boot (hand-over off) or a night. Earlier try, 2026-12-21 indoors on release 709: a live star view kept up by one client (test_connection and get_view_state every 0.4 s) and a second client polling `scope_is_moving`, `scope_get_equ_coord`, `get_view_state` and `get_wheel_position` as fast as it could for four minutes, 8,542 polls (about 35 a second), none failed, the stock imager's pid stayed the same and the kernel log showed no fault. So that poll alone does not do it; the crash needs something else the app was doing at 20:33 (the app was in a live view)

**Picked up in.** if it happens again: turn the recorder on first (`handover.sh record on`) and read the last requests before the crash

## D06 · Frame quality gate: tune the thresholds on the sky

Tags: night. Status: partly done. Was row 25 of the old table.

**Item.** Frame quality gate: the thresholds (a frame is poor under 0.5 of the median star count, or over 1.3 times the median star width or elongation, after 5 frames; the width figure was tuned on the sky 2026-12-20, the elongation figure has not been seen against real trailing) and the gate costs a second star extraction per frame. BUILT 2026-12-20 (design `superpowers/specs/2026-12-20-frame-quality-gate-design.md`), SEEN ON THE SKY 2026-12-20 (`validation/night-2026-12-20.md`): +200 steps of defocus dropped 2 frames at 1.5, +500 dropped 4 in a row, both `poor_quality`, and the flags decided what was saved. Stock has no `set_stack_setting` (103); the two flags are read from `get_setting`'s `stack` block when a stack starts, so changing them mid-stack applies to the next stack

Night 2026-12-22: with deliberate nudges, no nudged frame was rejected (stars seen twice, up to 40 arcseconds), and a stack that began drifting took its trails as the baseline (`validation/night-2026-12-22.md`). The thresholds are relative, so neither is a tuning matter: a jump shows as two stars rather than a long one, and needs a measure of its own.

2026-12-30: a stack of M97 began with the mount still (D104); the first eight frames, streaks 7 to 9 times longer than wide, went in during the warm-up and every star of the stack carried a line. Frames over an elongation of 3 are now dropped from the first (host-tested, not yet on a unit).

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

## D10 · Hours-long hand-over runs with stars

Tags: night, owner. Status: partly done. Was row 29 of the old table.

**Item.** Camera hand-over: hours of stock camera-less and stars. 2026-12-18: a 75-minute star-mode stack through the front ran with no drops (458 of 459 frames, memory flat, 29 C; `validation/night-2026-12-18.md`); several hours and the app on it stay open. The app itself is DONE (the owner's app runs from 2026-12-14 on, `docs/validation/app-run.md`; reboot and a stackd crash were proved 2026-12-14)

Night 2026-12-22: a second 76 minute run, 380 of 390 stacked, memory level (`validation/night-2026-12-22.md`).

Night 2026-12-30: view plans ran from evening to the park with no daemon restart, `stackd` at 172 MB after (`validation/night-2026-12-30.md`). Driven by a test client; the app on it through a whole night stays open.

**Deferred.** 2026-12-14

**Why.** needs the owner and a night

**Picked up in.** `docs/validation/app-run.md` and the next night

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

## D15 · Plate solver on single live frames (done on the sky; the rest)

Tags: night. Status: partly done. Was row 34 of the old table.

**Item.** Plate solver on single live frames (DONE 2026-12-18 on the sky: 0.5 s and 2 s frames solve in 0.2 to 1.4 s, hinted or whole-sky, in a dense field; in cloud they fail in 10 to 14 s with 251; `validation/night-2026-12-18.md`); and the part of the star-mode camera trace that needs stars (a running stack, the private `'V'` 0xc6 payload, how a long frame period is set). The indoor part of the trace was run 2026-12-13 (`docs/validation/imager-camera-path.md`, last section)

**Deferred.** 2026-12-10

**Why.** need a clear night

**Picked up in.** `docs/validation/night-tests.md`

## D16 · Send spec corrections upstream

Tags: owner. Status: open. Was row 35 of the old table.

**Item.** Sending spec corrections upstream (main table 275 vs 264/269, 4701 `play_sound`, magnetometer thread exits on `EINTR`)

**Deferred.** 2026-12-10

**Why.** not blocking

**Picked up in.** any time

## D17 · Front slots against a slow-drip peer

Tags: host. Status: open. Was row 36 of the old table.

**Item.** Hardening the front's slots against a slow-drip peer (1 byte every <15 s holds one of the 2 slots, as with the stock imager under R40)

**Deferred.** 2026-12-10

**Why.** matches stock behavior; only a hostile LAN peer gains anything

**Picked up in.** a front hardening pass (for example a per-line completion deadline)

## D18 · Synthesized Version greeting for outside clients

Tags: host. Status: open. Was row 37 of the old table.

**Item.** A synthesized `Version` greeting for outside clients (the front drops the imager's loopback greeting, which reports the internal view)

**Deferred.** 2026-12-10

**Why.** R5: clients must not wait for it; seestar_alp reads the version from `get_device_state`

**Picked up in.** when a client is found that displays the greeting

## D19 · Front minors from the build review (triaged; the rest harmless)

Tags: host. Status: partly done. Was row 38 of the old table.

**Item.** Front minor findings from the build review, triaged 2026-12-22 against the current code. DONE: the refusal log (one line a minute, not one per refused connection) and a test that nothing the imager sends is sent back to it (`ToUpstream`). Still open, none seen to matter: `RecordError::Size` doubling and no zeroize (both are in `seestar-crypto`, not the front), lossy UTF-8 on request lines (a line with invalid bytes is parsed with U+FFFD in them, as before), no test of a blocked upstream write, and "and others" that the review ledger named and no longer exists

**Deferred.** 2026-12-10

**Why.** none affects a client

**Picked up in.** a front tidy-up pass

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

## D22 · pi_get_time after 2038 fails on the 32-bit time_t

Tags: blocked. Status: open. Was row 41 of the old table.

**Item.** `pi_get_time` after 2038-01-19: it fails with 207 on the unit's 32-bit `time_t`

**Deferred.** 2026-12-10 (stage 1)

**Why.** not reachable for years; needs a 64-bit time path on the unit

**Picked up in.** a 64-bit `time_t` userland, or a time source that does not go through `time_t`

## D24 · Stage 1 review minors (triaged; none matter)

Tags: host. Status: open. Was row 43 of the old table.

**Item.** Stage 1 review minors, triaged 2026-12-17 against the current code. Still open, none seen to matter: inflight updates share the dispatch lock with stock writes, and chained 30 s stock writes on a wedged stock (only a wedged stock shows either); settling by id only, and `lose()` releasing held requests at once (conservative, never wrong in the app runs); the daemon does not re-seed when stock restarts (write-through values are also written to stock's own files, so they survive its restart; it matters only if stock's state changed behind our back); whitespace-only lines close a client before the handshake (fail closed; stock's behavior for a blank line is now recorded (2026-12-21, loopback 4700): it ignores blank lines, no reply and the connection stays; whether the app ever sends one is not known, so the front still closed such a client before the handshake; DONE 2026-12-22: the front now ignores a blank line, before and after verification, as stock does, `a_blank_line_is_ignored_before_and_after_verification_as_stock_ignores_it`); the sealed path relays the original text, not a re-serialized one; parity fakes model unsigned ids only; weak wiring regexes and state-file tests

**Deferred.** 2026-12-10 (stage 1 reviews)

**Why.** each was triaged can-wait by the final review and again on 2026-12-17: none changes what a client gets today, and the front's relay is the one place a tidy-up can break the app, so none was changed without evidence from stock

**Picked up in.** a front and system tidy-up pass, when a recorded blank-line or wedged-stock case gives a reason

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

## D27 · Blind (no-hint) plate-solve fallback (tetra3 ruled out)

Tags: host. Status: open. Was row 46 of the old table.

**Item.** A blind (no-hint) plate-solve fallback. Spike 2026-12-11: a whole-sky tetra3 database (Gaia DR3 G<10.5, one scale 0.6-0.85 deg) solved 1 of 31 sampled saved frames with no hint (the rest timed out at 5 s), was 290 MB packed with about 800 MB of patterns in RAM and took 16 min to build; the default dense settings did not finish in an hour. tetra3 blind is ruled out. Stock does not solve with a small hint radius: its `solve-field` command carries `-3 ra -4 dec -5 180` (a 180 degree radius, so blind in position) and `-H -L` pixel-scale bounds from focal length, pixel size and binning. The astrometry.net index files our reference harness uses for these frames (series 4100, scales 7-10) total about 335 MB (165, 95, 50, 25), so that, not ASTAP (about 900 MB), is the first candidate: it is what stock ships and a fixed scale band needs few indexes. olive-solve's own "blind fallback" (checked 2026-12-11 in rev 03a72e2, after the olive-solve author's comparison PDF in `docs/`) only clears `attitude_hint` and searches again in the same loaded database, so with our regional tiles it is not a whole-sky search and gives nothing new; we already solve with no attitude hint. Plan: seed with the mount position, then the last good solve, then the neighboring tiles; fall back to astrometry.net only if those fail and a case needs it

**Deferred.** 2026-12-11 (stage 2, owner)

**Why.** olive-solve with a position hint is the stage 2 solver; look elsewhere only if a case without a usable hint matters

**Picked up in.** stage 4 or 5, when solving serves goto and polar alignment

## D28 · Camera daemon: direct I2C exposure control, the vendor ISP path

Tags: indoors. Status: partly done. Was row 47 of the old table.

**Item.** Camera daemon that owns the sensor and serves frames (DONE: `freestar-camerad`; 10 s frames stack on the sky); direct I2C exposure control; the vendor ISP path

**Deferred.** 2026-12-11 (stage 3 design)

**Why.** stage 3 was a library and a command only; see `docs/superpowers/specs/2026-12-11-camera-design.md`

**Picked up in.** stage 4 (imaging)

## D29 · Stage 2 review minors (solver harness)

Tags: host. Status: open. Was row 48 of the old table.

**Item.** Stage 2 review minors still open: the catalog's parse time is in no timing field; harness `run` also solves top-folder frames `fetch` skips; a SIGKILLed rsync can leave a hidden temp copy with site cards (checked by hand on 2026-12-11: none); the faint-star test is seed-pinned

**Deferred.** 2026-12-11 (stage 2 reviews)

**Why.** none produced a false solve or a leak on the saved frames

**Picked up in.** a solver tidy-up pass before the solver becomes a daemon

## D30 · Stage 2 task-review minors, per module

Tags: host. Status: open. Was row 49 of the old table.

**Item.** Stage 2 task-review minors, per module: **extract** (no length assertion in `bin_bayer`: `read_frame` guarantees the length, so left); **build_tiles.py** (a missing value becomes 0.0: checked 2026-12-23, harmless, the Gaia query selects `phot_g_mean_mag < 12` so a magnitude is never missing); **annotate** (loose catalog-count test bound; targets centered on the hint, not the tile); **tests** (temporary directories left on a failed assert); rustfmt is not installed for 1.94.1, so `cargo fmt` was never run

**Deferred.** 2026-12-11 (stage 2 task reviews); 2026-12-17: the BZERO 0 clamp test, the star-cap-keeps-the-brightest test and the `TileError` docs are in

**Why.** each was graded Minor and none affects a solve on the saved frames

**Picked up in.** the solver tidy-up pass, with the stage 2 review minors row above

## D31 · Special stacking modes (comet, star trails, meteors, star removal, AVI)

Tags: host. Status: partly done. Was row 50 of the old table.

**Item.** Special stacking modes: comet, mosaic stacking, star trails, meteor and trail detection, star removal; AVI and planet recording (the scenery view's RTSP stream and mp4 recording were built 2026-12-18)

**Deferred.** 2026-12-11 (stage 4 plan, owner agreed)

**Why.** not needed for a stock-equivalent live stack, and each is a sizeable algorithm of its own

**Done 2026-12-28.** Star trails and a streak picture (satellites, planes, meteors): `freestar-stack --trails` and `--streaks` on saved
sub-frames (`specs/2026-12-28-trails-streaks-design.md`, `validation/stack-on-unit.md`). Comet stacking stays deferred (owner, 2026-12-28).
Also not done: a way to capture untracked frames for long trails, and anything in the app.

**Picked up in.** after 4z, one at a time, if wanted

## D34 · Stock's stacks are not linear on bright stars

Tags: host. Status: open. Was row 53 of the old table.

**Item.** Stock's stacks are not linear on bright stars (several times brighter than a linear debayer and mean on the same sub-frames); find what stock does (tone curve, sharpening or deconvolution) and decide whether to match it. Also our mid-brightness stars are about 20% fainter in aperture flux (bilinear debayer and warp blur): a bicubic warp or a sharper debayer that does not cost noise

**Deferred.** 2026-12-12

**Why.** traced in `stack-on-unit.md`; signal-to-noise on mid stars is already 0.92 of stock's. 2026-12-17: found to be mostly sharpening, not a tone curve: stock's stars are about 30% narrower (half-flux diameter 2.63 px against our 3.82) at the same flux, plus a further lift above flux 5000 and clipped cores. 2026-12-17: the owner chose stock's look; a luminance Richardson-Lucy step is built and checked on the unit (star width 2.67 px against stock's 2.63). Still open: stock's peaks are 1.8 to 2 times ours at the same flux, its flux above 5000 is 1.3 times ours, and our background is a little grainier

**2026-12-24, a second unit and sky** (`validation/stack-color.md`): on the 580 frames of one of stock's own stacks, ours and stock's are the same picture in green (flux and noise within 3%). Stock's red is 2.2 times ours and its blue 1.4 times, because stock scales red and blue to make the sky neutral where we shifted them; `balance_background` now scales, and star color is within 4% of stock's on two star fields. Stock's gains are the ratio of the planes' means; on M 42 the nebula pulls the mean and stock's sky has a blue-green cast, which ours, scaled by the medians, does not (a difference from stock, kept on purpose; the owner's to overrule). Still open: stock's stars are as narrow as our sharpened ones at the signal to noise of our unsharpened stack.

**Picked up in.** phase 4d (live stack), when the owner has seen both stacks side by side

## D35 · Live view gaps (failure shape, modes other than star, ffff images)

Tags: indoors. Status: open. Was row 54 of the old table.

**Item.** Live view: a camera failure mid-view now ends the view with `fail` events (ours; stock's failure shape is unknown); view modes other than `star`; the words in an image header (bytes 24 to 29): now known 2026-12-17 (`03e8 0001` then a frame counter, one per image, `ffff` on about every second live-view image; `validation/night-2026-12-17.md`), and now sent as a per-stream image count (host-tested, ships with the next release); stock's `ffff` on about every second live-view image is not copied, its cause is not seen

**Deferred.** 2026-12-12 (stage 4c)

**Why.** `star` is the mode the stack and every other phase needs; the words are ignored by the open client (2026-12-23: a view service restart freezes the picture with no event; backing out recovers. `validation/app-tour-on-unit.md`.)

**Picked up in.** before 4z, with an owner-approved app run on a Freestar boot

## D36 · Star-mode camera trace under strace (needs stars)

Tags: night, owner. Status: partly done. Was row 55 of the old table.

**Item.** Star-mode camera trace under strace (night test 1): the indoor part is DONE 2026-12-13 (arm and wheel closed, no stars). What still needs stars: a stack past `Initialise`, dither and tracking, the private `'V'` 0xc6 payload (strace prints a pointer, so a different tool or a driver-side print would be needed)

**Deferred.** 2026-12-11

**Why.** next clear night with the owner

**Picked up in.** `docs/validation/night-tests.md`

## D37 · Live stack gaps (4d)

Tags: night. Status: open. Was row 56 of the old table.

**Item.** Live stack gaps (4d)

**Deferred.** 2026-12-12

**Why.** Since done: `freestar-stackd` runs as a service under the hand-over, the front does the goto steps before a stack and maps the view state, and stacks solve on the sky. Not done as first listed (check each before picking it up): `iscope_start_stack`'s stock polar-alignment and goto steps (4g to 4i), the stock `Stack` view-state nesting inside `get_view_state` (the front maps it at 4z), dark-library use (4e), batch stacks, dither (own row below), `can_annotate`/annotation, `jpg_name` thumbnails (the filer makes them on demand), a camera failure mid-stack now reads `fail` with an event (shape ours), the real-sky solve proof (needs a night).

**Picked up in.** phase 4d

## D38 · Stack dither (works on the sky; what stock syncs to and waits is open)

Tags: night. Status: partly done. Was row 57 of the old table.

**Item.** Stack dither: stock honors the app's `stack_dither` `{pix, interval, enable}` by `scope_fine_move` then `scope_sync` every `interval` good frames; under the hand-over `freestar-stackd` runs the stack and nothing reads the setting, so our stacks (M81, the mosaics) are undithered. Design approved 2026-12-22 (`docs/superpowers/specs/2026-12-22-stack-dither-design.md`). Host part DONE 2026-12-22 (front `dither.rs`, tested against fakes): reads the setting, counts good frames, steps with `scope_fine_move`, logs the mount's reported shift per step; it moves nothing until `dither_speed_per_pixel` is set in `front.json`. Measured indoors 2026-12-22 (design note): the mount follows a step (no sync needed to keep its coordinates), 16 arcseconds per speed unit, so `dither_speed_per_pixel` is about 0.15 (computed from the optics, not yet checked on the sky; the default stays 0 until a night proves it). A read-only review the same day found and the host part fixed: steps cut by the guider's clamp at a high altitude were lost for good (a step is now asked from where the mount is, and cut to the altitude's reach), a count that overflowed, a step taken after a stop that came during the count read, two watches at once after a quick restart, and no test of the wiring. Still night work: check that value and the axis signs on solved frames, what stock syncs to after a step (none is sent here), stock's wait after a step, and whether trailed frames from a step are all dropped by the quality gate

Seen 2026-12-22 while fixing autofocus: a camera stream left open hands out up to four queued frames first, so after a dither step the next frames stacked may be ones taken during it; check this with the gate's drops.

Night 2026-12-22: 0.15 moves the stars about the pixels asked. A trailed frame was stacked; fixed with `mount_moving`. 2026-12-31: 0.15 is the default
(one speed unit measured 15 arcsec in declination). Left: what stock syncs to and how long it waits.

**Deferred.** 2026-12-22

**Why.** the stack's own gap list lumped it with others; found when the owner asked whether we dither

**Picked up in.** `docs/superpowers/specs/2026-12-22-stack-dither-design.md`

## D39 · Dark library gaps (4e): the app run and a stacked picture with a flat left

Tags: indoors, owner. Status: partly done. Was row 58 of the old table.

**Item.** Dark library gaps (4e)

**Deferred.** 2026-12-12

**Why.** The sensor temperature: stock's `get_sensor_temperature` reads the MPU-6500 IMU (`iio:device1`). Confirmed 2026-12-12: with stock stopped and the IIO buffer switched off, `in_temp_raw` read 1175, and `(raw + 7011) x 2.995178 / 1000` is 24.52 C, between stock's own readings of 24.50 C (before) and 24.57 C (after, warming). The SoC thermal zone reads about 15 C higher and does not track it; the TMP102 at I2C 5/0x48 is not the source. `in_temp_raw` returns EBUSY while `buffer/enable` is 1, and stock leaves it at 1 even with the stock world stopped and no process holding the device, so a reader has to switch the buffer off (and back on for stock) or be the one that owns the IMU. BUILT 2026-12-13 (host-tested; seen on the unit 2026-12-14, release 369: IMU 25.8 C against SoC 40.5 C, read only while stackd stacks): `freestar-stackd` reads the IMU while the stock imager is not running (it switches the IIO buffer off, reads, puts it back) and names and picks darks by that, and serves it as `freestar_sensor_temperature_celsius`; with stock running it reads nothing. The 41.4 C master of 2026-12-13 was named by the SoC zone, so its real sensor temperature was about 15 C lower. (2026-12-23: moved off the unit's library, to `darklibrary-mislabeled-aside`. The other masters predate high conversion gain and still fit: see `validation/stack-on-unit.md`.) The wheel is not moved by `start_create_dark` (the caller closes it; the front does at 4z). Master is a median, stock's looks like a mean. Bias and flat frames, `set_calib_frame`/`get_calib_frame`, `start_create_calib_frame`, `restore_factory_calib_frame`, and the stock `start_exposure` semantics beyond a single saved frame are not done.

**2026-12-24.** Bias and flat frames are built and host-tested (`superpowers/specs/2026-12-24-calib-frames-design.md`): `start_create_calib_frame`, `get_calib_frame`, `set_calib_frame`, `restore_factory_calib_frame`, the `CreateCalibFrame` event, and the flat applied in the live stack. Run on a unit the same day (`validation/calib-frames-on-unit.md`): a bias with the wheel closed, a flat against a light panel, the refusals, the stop, and a stack that names the flat. Left: the methods through the front and the app (indoors, with the hand-over on), a stacked picture with a flat (night), and the stock `start_exposure` frame types. The rest is D87.

**2026-12-27.** The methods were run through the front on the unit (`validation/calib-frames-on-unit.md`). Left: the calibration screen in the app, and a stacked picture with a flat, which needs a light panel for the flat and then works indoors on replayed frames (`validation/replay-on-unit.md`).

**Picked up in.** phase 4e

## D40 · Telemetry beyond metrics

Tags: host. Status: partly done. Was row 59 of the old table.

**Item.** Telemetry beyond metrics

**Deferred.** 2026-12-12 (owner asked for a plan)

**Why.** Traces: DONE 2026-12-17, host-tested and SEEN ON THE UNIT 2026-12-17 (release 588, the owner's Tempo over plain `http://host:4318`; spans for camerad `stream` (exposure, gain, frames), guider `request` (method, code) and stackd `frame`/`capture`/`solve`/`stack` reached it; the exporter is http only, so a Tempo behind https needs its plain OTLP port), for `freestar-camerad` (one span for each capture and each stream, with its settings and frame count) and the guider (one span for each request: the method from a fixed list, else `other`, the reply code, never parameters or replies); each takes `--otlp URL`, from `camerad.env` or `guider.env` under `/home/pi/freestar` (stackd already had them). NOT done for the front: a request goes out on one thread and its reply comes back on another, so a span has to be kept with the request's in-flight record in the core of the relay, a change that is not worth the risk until a latency question needs it; log shipping from journald to VictoriaLogs (needs a forwarder; the second VictoriaLogs datasource points at `localhost:9428` and is refused); (the IMU temperature is a metric since 2026-12-13, `freestar_sensor_temperature_celsius`); guider, front and updater metrics; TLS and authentication on the metrics port. Review minors (2026-12-12): drops that never reach the solver (`not_grbg`, `size_mismatch`) add a 0 s observation to the solve histogram; the `freestar_stack_frames` gauge keeps the old count after a restart until a frame stacks; a stop that interrupts the camera stream counts as a failed frame; the accept loop has no drop guard on its client count and spins on a persistent accept error (EMFILE); NaN or infinite observations render invalid text; the README example binds `0.0.0.0`.

**Picked up in.** metrics first; `docs/superpowers/plans/2026-12-12-telemetry.md`

## D41 · Log export to VictoriaLogs

Tags: host, owner. Status: partly done. Was row 60 of the old table.

**Item.** Log export to VictoriaLogs

**Deferred.** 2026-12-12

**Why.** Not built, by decision (2026-12-12, owner agreed). CORRECTION 2026-12-21: the journal was persistent across reboots but NOT across installs (it lived on the root's writable layer, which an install resets), so the logs of the 2026-12-20 stock crash were gone by the next morning. FIXED in the next release after 709 (host-tested, not yet on the unit): `freestar-journal.service` binds a journal directory on p5 (`/home/pi/freestar/journal`, capped at 48 MB) over `/var/log/journal`, so installs keep the old boots (SEEN ON THE UNIT 2026-12-21, release 714: the boot before the install is listed with `journalctl --file='/home/pi/freestar/journal/*/*.journal' --list-boots`; a plain `journalctl` shows only the boots since the last install, because each install changes the machine id). SHIPPING OFF THE UNIT BUILT 2026-12-21 (owner asked; their own Grafana, so nothing is scrubbed): `freestar-logship.service` (`logship.py`, Python standard library, the unit has no curl) posts the whole journal (kernel, the Freestar daemons, stock world, system units) to the VictoriaLogs server named on one line in `/home/pi/freestar/logship.url` (not in the image or the repo; the service does not start without it), labels `app=freestar` and `unit`, and saves its place in `/home/pi/freestar/logship.cursor` only after a batch is accepted. Host-tested against a fake server. SEEN ON THE UNIT 2026-12-21 (release 719): every unit's lines found in Grafana; it is a soft failure (no network dependency, nothing ordered after it, backoff to a minute, low priority), shown by starting before Wi-Fi was up and by pointing it at a dead address on purpose (the scope carried on). The wider scope (everything, not only `freestar-*` daemons) follows the owner's "no scrubbing" answer: to narrow it, add `-u` options to `journal_command`. The reasoning below that the unit-name filter was needed is superseded by that answer. Original reasoning: the daemons log little by design, and metrics and traces answer the night-run questions. Shipping it is a privacy risk as well as work: `freestar-stock-world` output sits in the same journal under a `freestar-*` unit name and may carry the observing position, and `systemd-journal-upload` (not in the image) cannot filter by unit, so a forwarder that sends only the Freestar daemons and never `freestar-stock-world` would be needed, with the NAS address in a config file on the unit and a no-coordinates check on what it sends. The root filesystem is 88% full (591 MB free). Until then: `ssh pi@<unit> sudo journalctl -u 'freestar-*' --since today`.

**Picked up in.** a daemon starts logging real diagnostics (the guider on a long run), a failure the spans and metrics cannot explain, or wanting several units' logs in one place; the owner; VictoriaLogs on the NAS takes journald and syslog input (514 is published)

## D42 · Whole-sky solver tiles, finer drop reasons, 2 s standalone solves (superseded for tiles)

Tags: host. Status: partly done. Was row 61 of the old table.

**Item.** SUPERSEDED for the tiles 2026-12-17 (astrometry.net fallback; finer drop reasons DONE 2026-12-17, host-tested: the metric and trace labels now name every solver reason; the 2 s standalone misses remain): Whole-sky solver tiles, finer drop reasons, 2 s standalone solves

**Deferred.** 2026-12-13

**Why.** From the 2026-12-12 sky night (`validation/sky-night-2026-12-13.md`): ten tiles exist (four were added on 2026-12-12 to 13: the Pleiades, Orion, Taurus and Gemini), so most fields fail `no_tile`, and a whole-sky set at about 11 minutes a tile needs a faster build or a tile on demand (the reason labels now name `no_tile` and `no_hint`); standalone `freestar-solve` missed three saved 2 s sub-frames the stack solved, then solved 9 of 9 on a re-run (not reproduced, unexplained); stock's `frame_errcode` 530 and 8 drops in its own stack on that field were not looked into.

**Picked up in.** tile build with the owner-approved Gaia queries, then the next clear night; the owner

## D43 · Epoch of the pointing hint

Tags: host. Status: partly done. Was row 62 of the old table.

**Item.** Epoch of the pointing hint

**Deferred.** 2026-12-13

**Why.** Stock's `target_ra_dec` and `scope_get_equ_coord` are coordinates of date; the solver and catalog are J2000 (offset 0.4 degrees in 2026: `validation/sky-night-2026-12-13.md`). DONE 2026-12-13 for the hint: `freestar-stackd` precesses the app's `ra_dec` to J2000 before the solver sees it (`daemons/imaging/src/epoch.rs`, tested against the measured Pleiades shift). The way back (`to_j2000`, `of_date`) exists for the goto centering, which is host-tested; the goto centering was proven on the sky 2026-12-18 (`validation/night-2026-12-18.md`). Still open: any RA/Dec written for the app (stack headers are J2000).

**Picked up in.** goto centering (4i) or the switch-over (4z); stages 4i and 4z

## D46 · Blind solve: what diofinder does

Tags: host. Status: open. Was row 65 of the old table.

**Item.** Blind solve: what diofinder does (mconsidine, 2026-12-13)

**Deferred.** 2026-12-13

**Why.** His database is built for the camera's own field (about 11 to 14 degrees, stars brighter than mag 7), so blind solves worked and only took longer; they were fastest, and sparse fields faster than dense, when the extractor kept about 20 to 30 stars (stars extracted from the image, not patterns). Before extraction he applies an asinh gain map and a background extraction with a dark-frame estimate; the levers are exposure, gain and sigma (higher sigma lets fewer candidates through). The S50's field is about 1.27 x 0.71 degrees, so the matching database is a magnitude-10 one and far larger. Retry the blind spike with the extracted-star cap at 20 to 30, a per-region cap on catalog stars, and a matched filter and temporal background cache (our extractor already does olive-solve's local-mean background, 25 px window, global-RMS noise: the same as his "legacy" path); compare on the Mac against the saved frames. His database and image builds are public (`astro_databases` and the diofinder repo with its GitHub Actions); read 2026-12-13 with the owner's approval: his database is G<=8 (63,491 stars) in a 13 to 14 degree band for a fixed 13.64 degree lens with a +-0.3 degree search window, built with cedar-solve and olive-solve, and he caps the stars passed to the solver at 50.

**Picked up in.** the blind-solve retry, a Mac-only spike; stage 4 or 5

## D48 · Stock's two ScopeTrack events at a star-view start

Tags: owner. Status: partly done. Was row 68 of the old table.

**Item.** Stock's star-view start sends two `ScopeTrack` events (`off`, `manual` true then false, with the mount's reason, for example `below horizon` 270); ours sends none

**Deferred.** 2026-12-21

**Why.** The `Setting` event on a view stop is BUILT (viewd reads the four `stack` look members from stock's `get_setting`, as stackd reads `dbe_enable`, and sends it between the two `View` cancels; host-tested). `ScopeTrack` is left out on purpose: in stock it reports the mount's own tracking attempt at the view start, which the view daemon does not make, so an event would claim something that did not happen. The app works without it.

**Picked up in.** The app shows stale tracking state after a view start. Then the guider (which owns the mount) says whether tracking is on, and the front sends the event from that.

## D49 · Spec events for imager functions we do not have (AutoExp, BatchStack, ...)

Tags: host, day. Status: open. Was row 69 of the old table.

**Item.** Spec events for imager functions we do not have: `AutoExp`, `BatchStack`, `PlanetStack`, `FindStar`, `CreateHPC`, `CreateCalibFrame`, `Annotate`, `ScanSun`, `ObjectTrack`, `CheckPhotoMetry`, `ExportImage`, `GoPixel`, `Sleep` (registry rows `to-build`, `daemons/events/registry.json`)

**2026-12-24.** `CreateCalibFrame` is built (registry row `ours`, owner imaging).

**Deferred.** 2026-12-21

**Why.** The event system (`docs/superpowers/specs/2026-12-21-event-system-design.md`) moved every event we send to one crate and made a table of every spec event; these have no sender because the functions behind them are not built (stock still has them when the hand-over is off). Each is its own design

**Picked up in.** When the function is built: add the constructor, change the registry row to `ours`

## D50 · Spec events for imager plumbing (Alert kinds, AppStateChange, ...)

Tags: host. Status: open. Was row 70 of the old table.

**Item.** Spec events for imager plumbing: `Alert` kinds other than the connection limit, `AppStateChange`, `CameraStateChange`, `AutoOpenDevice`, `SelectCamera`, `SecondView`, `ViewTargetNameChanged`

**Deferred.** 2026-12-21

**Why.** Registry rows `to-build` (`Alert` is `ours` for code 429 only). Under the hand-over our camera daemons own the camera, so stock can no longer report its open and close, a reconnect, or a name it matched; today a camera failure reaches the app as ordinary `fail` events of the view or stack

**Picked up in.** After the app is run against a hand-over camera failure and shows whether it needs them (`[owner]`); then constructors in `daemons/events` and senders in the front

## D51 · Spec events for the guider (AppState, MountConnection, ...)

Tags: host. Status: open. Was row 71 of the old table.

**Item.** Spec events for the guider: `AppState`, `AutoCloseMount`, `AutoOpenCamera`, `MountConnection`, `StarPos`, `Temperature`

**Deferred.** 2026-12-21

**Why.** Registry rows `to-build`. The guider is our own daemon, so these are ours to send; none is known to be needed by the app, and `StarPos` and `Temperature` need guide-camera state the guider does not hold

**Picked up in.** When guiding is exercised on a night run and the app is seen to want them

## D52 · The app leaves continuous capture when the hand-over stops the live view

Tags: owner. Status: partly done. Was row 72 of the old table.

**Item.** The app leaves continuous capture when the hand-over stops the live view before a stack start

**Deferred.** 2026-12-14

**Why.** FIXED in the front the same day (release 410), host-tested: the stop is silent, so the app never sees the view cancel (on stock the stack starts inside the view, event route View/Initialise). Open: stock first captures a dark (DarkLibrary events, route View/Initialise, about 45 s) before it stacks; ours picks a library dark and stacks at once, so the app's "Capturing dark frame" screen is not shown.

**Picked up in.** Seen on the unit; picked up after the owner's next run.

## D53 · Continuous capture, first cut

Tags: night. Status: partly done. Was row 73 of the old table.

**Item.** Continuous capture, first cut (release 411 or later): stackd reads `stack.cont_capt` and `stack.capt_num` from the stock imager at each start and, with it on, sends stock's observed events (Initialise, `Stack working cont_capt_frame`, `frame_complete`, a fail 263 when nothing stacked) and stops after n frames. Not done: the initialization's auto-focus sweep and dark capture (stock ran them first; ours starts at once), the success terminal event (guessed `complete`; never seen), and stock's odd counts (stacked equalled dropped when nothing solved; ours counts truthfully).

Night 2026-12-22: stock's run ends with `Stack fail` at the count and saves no stack; no success event was seen in two runs (`validation/night-2026-12-22.md`).

Night 2026-12-22: ours ran 4 of 4 on the sky with autofocus, and now turns `cont_capt` off at the end as stock does. Left: a dark capture at the start, and stock's success event, if it has one.

2026-12-26 on the sky, in EQ (build 968): a 5-frame continuous capture ran the wheel, the focus sweep and `Initialise`, then `Stack working cont_capt_frame` 0 to 5 and `complete` with 5 stacked and none dropped. Stock's own success ending is still not recorded.

**Deferred.** 2026-12-14

**Why.** Host-tested only.

**Picked up in.** Next night on the sky, or another stock run with stars, to see the success end.

## D54 · Recording a pure stock boot

Tags: indoors. Status: open. Was row 74 of the old table.

**Item.** Recording a pure stock boot (no front there): the session recorder (approach B) records through the front, so the baseline is stock imager plus our guider and front. Approach A, a passive sniffer on the unit (Python AF_PACKET; no tcpdump) with offline decoding on the Mac using the app key, was considered and not built.

**Deferred.** 2026-12-15

**Why.** The front's recording covers the hand-over off and on, which is what the app runs need.

**Picked up in.** Build A if a stock-only wire trace is needed (a method our guider answers differently from stock).

## D55 · The replayer's shape rules are first guesses

Tags: owner. Status: open. Was row 75 of the old table.

**Item.** The replayer's shape rules (which events are noise, how events map to a request's window, batch handling) are first guesses.

**Deferred.** 2026-12-15

**Why.** Need a real pair of recordings (hand-over off and on, the same continuous capture).

**Picked up in.** After the first recordings (the owner runs them).

## D56 · Replayer: later work (heartbeats done)

Tags: owner. Status: partly done. Was row 76 of the old table.

**Item.** Replayer, DONE the same day: heartbeats (`test_connection`) are no longer steps or window breaks, and the replay sends its own every 5 s (the front closes an idle client). DONE the same day: the front adds `isp_range_exp_us` [30, 1000000], `isp_range_gain` [0, 400] and `wide_cam` false (stock's values, read from stock with the camera) to `get_setting` while the hand-over is on, and corrects the camera-less `isp_range_exp_us_scenery` [0, 1000000] to [30, 1000000]. STILL OPEN, seen replaying a stock recording against the front: `iscope_match_target_name` answers 100; stock's start of a continuous capture sends `ContinuousExposure cancel`, `View working`, the wheel moves and the auto-focus events, ours sends only `Initialise`

**Deferred.** 2026-12-15

**Why.** the recording that showed it was deleted (it held the site); the app ran 414 and 425 without the missing members or events being a visible problem

**Picked up in.** the next app run: record it, replay it, and fill what the app shows it needs

## D57 · AutoFocus events (partly done)

Tags: night, owner. Status: partly done. Was row 77 of the old table.

**Item.** PARTLY DONE 2026-12-17 (release 568): ours now sends `AutoFocus` `working` with `result` (`x_scale`, `y_scale`, `points`, `status_flag` 1) after every sample, host-tested; each move waits by the clock (0.8 s plus 1.5 ms a step), so a sweep takes about 12 s, nearer stock's 17 to 24 s. Seen 2026-12-18 on stars: a sweep in the Double Cluster took 19 s, 9 samples from 1403 to 1723, best 1591 (stock's 17 to 24 s). Not seen: the app drawing the graph. Was: Auto-focus curve: stock sends `AutoFocus` `working` events with a `result` (`x_scale`, `y_scale`, `points`, `status_flag`) after each sample of the sweep; ours sends none. Also our sweep takes about 3 s where stock took 24 s indoors

Night 2026-12-22 (`validation/night-2026-12-22.md`): a sweep on the Double Cluster completed in 31 s with a clean curve after release 837 (the sweep had measured frames queued before each move). Left: the app drawing the graph, and stock's result on the same field.

Night 2026-12-22: stock on the same field agreed (ours 1567 and 1570, stock 1570 and 1565). Left: the app drawing the graph.

2026-12-26 on the sky, in EQ: a sweep on M34 took 29 s, 9 samples from 1403 to 1723 with a clean V (minimum at 1563), and left the focuser at 1571.

**Deferred.** 2026-12-15

**Why.** Not seen to matter indoors (flat curve); the owner saw the "Autofocusing" label. The sweep's quality against stock needs stars

**Picked up in.** A clear night: compare the focus result, and the app's graph, with stock

## D58 · Initialise before a record-button stack that has a master

Tags: owner. Status: open. Was row 78 of the old table.

**Item.** Stock runs `Initialise` (wheel, focus) before the first stack of a session; ours never does for a record-button stack that has a master

**Deferred.** 2026-12-15

**Why.** With the opening steps in front the app's stop stayed dimmed (why is not known), and the rule stock uses is not known

**Picked up in.** Find which part of our opening steps upset the app, then run them once per session

## D59 · Planet mode and the rest of Moon mode

Tags: night, owner. Status: partly done. Was row 79 of the old table.

**Item.** Planet mode, and the rest of Moon mode (`solar_sys`) under the hand-over. MOON FIRST CUT BUILT 2026-12-17 (with the app's manual exposure and gain, and the view state's `target_type`, `planet_correction`, `scan_planet_tip` and `manual_exp`) (design `superpowers/specs/2026-12-17-moon-mode-design.md`, plan `superpowers/plans/2026-12-17-moon-mode.md`), host-tested: `viewd` starts a `solar_sys` view (a star view's raw frames at `SOLAR_START`, 10 ms and gain 0, a guess); the front slews twice and sends stock's recorded events with no solve, then the failed `AutoFocus`; a planet still answers 207

2026-12-26, in EQ: the Moon button (no coordinates) slewed and centered the disc on its own (1.06 degrees to 0.03, the disc lost once and found again); a frame of the video showed the whole Moon sharp and centered.

**Deferred.** 2026-12-16

**Why.** Not seen on the sky (the scope is inside). ANSWERED 2026-12-18 on the Moon: stock's Moon view is an RTSP video (H.264 1080 x 1920, 30 fps, port 4554, auto exposure), not 4800 frames; ours became the same (design `superpowers/specs/2026-12-18-moon-video-view-design.md`, release 646: the scenery stream with the exposure held at 3 ms unless the app changes it). Not seen on a real disc (the mount does not track in this view and the disc was out of frame). Open:  what `planet_correction` and `scan_planet_tip` do and whether stock centers on the disc; the Moon's tracking rate; planets (needs a recording with one up); stacking in this mode

**Picked up in.** Record stock's Moon and planet sessions on a clear night (camera trace with an approved strace window), then extend

## D61 · Scenery picture turns purple or gets a strip on the left

Tags: day. Status: open. Was row 81 of the old table.

**Item.** Scenery picture sometimes turns purple, or has a strip down the left that differs from the rest (release 490)

**Deferred.** 2026-12-16

**Why.** Seen twice, not reproduced on demand (and not in 14 more daylight cycles on 2026-12-18, `validation/scenery-daylight-2026-12-18.md`): direct camera streams with stalls and exposure changes, and many view sessions with autofocus, zoom, photo and video, were all normal. Likely the sensor frame arriving shifted by some rows (an odd shift swaps the color order; red and blue were exactly equal with green low). Stopping and starting the view cleared it Manual exposure shows a purple tint in very dim or very short pictures: probably noise clipped unevenly, not proven

**Picked up in.** When it is seen again. Then: have camerad check each frame's color order, log it and restart the stream (stacks read the same frames)

## D63 · App walk-through gaps (saturation, brightness, smart track)

Tags: night, owner. Status: open. Was row 83 of the old table.

**Item.** App walk-through gaps still open: star mode saturation, brightness and contrast, and smart track. The stacked picture is sent from release 503 but not yet seen in the app; DBE not yet judged on sky

**Deferred.** 2026-12-16

**Why.** Whether the app applies the sliders itself shows once it displays a stack (a clear night); smart track needs stock recorded following a subject. 2026-12-17: stock shows no stacked picture indoors (no stars, so `get_stacked_img` stays empty); read its header on a clear night, with a short stock stack, before the app run

**Picked up in.** `docs/validation/app-walk-2026-12-16.md`

## D64 · Goto review minors (the Sun check trusts the clock; the slew's path)

Tags: host. Status: partly done. Was row 84 of the old table.

**Item.** Goto review, minor, still open: the Sun check trusts the unit clock (a wrong clock moves the Sun; the mount clock is set from the same phone time, so comparing them proves little); only the end of a slew is Sun-checked, not its path (the mount moves its axes its own way, so the path would need the site and a model of the slew). DONE 2026-12-17: a raw `scope_goto` from any client is refused 207 by the guider itself within 30 degrees of the Sun (shared crate `daemons/sun`); `save_frame` skipping one queued frame only is harmless

**Deferred.** 2026-12-16

**Why.** Narrow; a manual move (`scope_move`, `scope_speed_move`) is the user's own and unchecked

**Picked up in.** Before any daytime use, the path check

## D65 · View plans: seen on the sky; the open gaps

Tags: night. Status: partly done. Was row 86 of the old table.

**Item.** View plans: SEEN ON THE SKY 2026-12-20 (`validation/night-2026-12-20.md`): a plan with `plan_target_af` and an LP item ran a goto, a focus, a 28-frame stack and ended with the wheel open (the focus's end event was not caught). `plan_target_af` (autofocus per target) is BUILT 2026-12-19: when it is true the runner ends the live view and runs one star auto-focus after each goto and before the stack, with the opening steps' events; a failed focus does not stop the item. Stock's own events and failure behavior for it were not recorded, so the route and the failure case are our choices; needs a night; a plan does not survive a restart of the front (it would need the plan, its start day and the stack state saved and resumed; a crash of the front is rare, so not worth the risk yet); `Target complete` and `ViewPlan complete` are guessed names; stock's behavior for a window not yet open was not recorded (ours waits); an after-midnight item written as a small minute count counts as passed. DONE 2026-12-17: `stack_total_sec` caps an item's stacking time; wide-camera items fail the target (207)

Night 2026-12-22: a two item plan with autofocus completed on the sky, with camerad killed during the second item; the plan restarted the stack itself (`validation/night-2026-12-22.md`).

Night 2026-12-30: two plans with autofocus per target, one replacing the other, ran to `viewplan_gohome` over a whole night (`validation/night-2026-12-30.md`).

**Deferred.** 2026-12-17

**Why.** Design `2026-12-16-view-plan-design.md`: none needed for the first night

**Picked up in.** The night recording in `validation/night-tests.md`

## D66 · Mosaic under the hand-over: stock's own panels

Tags: night, owner. Status: open. Was row 87 of the old table.

**Item.** Mosaic under the hand-over: the app sends one view start with `mosaic {angle, scale, star_map_angle}` and stock steps the panels itself; the panel events were not reached indoors

**Deferred.** 2026-12-17

**Why.** 2026-12-18: the same view start under the hand-over goes (goto, whole-sky fallback, stack) like stock's through the first 14 minutes; no panel step seen on either side (previous row)

**Picked up in.** the app window

## D67 · A velocity path for an open mount firmware

Tags: blocked. Status: open. Was row 88 of the old table.

**Item.** A velocity path for an open mount firmware (counts per second, a firmware watchdog, a table mode) behind the same methods

**Deferred.** 2026-12-17

**Why.** That firmware is not public and its protocol is not in `docs/`

**Picked up in.** When the firmware and its protocol document are public

## D68 · The .jpg and _thn.jpg beside a stack; the wheel after a plan

Tags: night, owner. Status: partly done. Was row 89 of the old table.

**Item.** The `.jpg` and `_thn.jpg` beside a stack are BUILT 2026-12-20 and SEEN ON THE SKY the same night (a stop that saves took 13.1 s and answered 0; the files were written beside the `.fit`); the wheel stays at the filter after a plan (stock's wheel after a plan was not recorded, so it is left alone rather than guessed). The `Unknown` name is FIXED 2026-12-17, host-tested: the front remembers the name of the latest `iscope_start_view` and gives it to a stack that arrives without one (the plan names its own)

Night 2026-12-22: after a plan without LP the wheel ended at 1.

Night 2026-12-30: after a plan that ended on items without LP the wheel was at 1.

**Deferred.** 2026-12-17

**Why.** Seen on the night run: stock wrote `.jpg` and `_thn.jpg` beside the `.fit` (the album does its own thumbnails, so only the name matters to the app). Plan: record stock's wheel after a plan on a clear night; decide the `.jpg` against the app. 2026-12-18: ours leaves the wheel at the LP position (2) after a plan with an LP item and parks (`viewplan_gohome`); stock's `set_view_plan` answered 207 twice from the same script on a stock boot (with and without a view running first), so the comparison was not made. Also ours sends `lp_filter` false in the `View working` of the stack after the LP wheel move (true only in the first, target `View working`); stock's is not recorded

**Picked up in.** the app window

## D69 · Stock mosaics are not paneled (spec corrected)

Tags: night, owner. Status: partly done. Was row 90 of the old table.

**Item.** CORRECTED 2026-12-21: stock mosaics are not paneled; the spec (`seestar-spec` `spec/control/mosaic.md`) has a canvas of the frame times `scale`, rotated by `angle`, and a grid planner that walks centers, driven by the stack. A mosaic is enabled only when `abs(scale) > 1.01` or `abs(angle) > 0.1`, so every run recorded before this date (`scale 1.0, angle 0`) was not a mosaic at all and its "no panel step" says nothing. A stock run with `scale 2.0` and `iscope_start_stack` was tried 2026-12-21: stock ran a 3PPA sequence (two `MoveByAngle` of about 2.3 degrees; trigger not known) and then refused the stack with `Initialise` `disk is full` (208) because p5 held 201 MB of old journals (since pruned, see `os/README.md`); no center was visited. DONE 2026-12-21 on stock after the disk was freed: it is a planned path of 244 positions of 4 frames on a rotated canvas (`validation/night-2026-12-21.md`, "Stock's mosaic, seen"). Next: the same under Freestar (expect one center and a stack, the front has no planner), then a design for the planner, the rotated canvas and its saved files. Was: Stock mosaic panel events

**Deferred.** 2026-12-17

**Why.** 17 minutes (2026-12-17) and 25 minutes (2026-12-18, 84 frames, one `star trails` alert 530) of a stock mosaic stack with the app's `mosaic {angle 0, scale 1.0, star_map_angle 0}` showed no panel change; ours (14 minutes, 2026-12-18, hand-over on) behaves the same: goto, stack, no panel step. Not a Freestar gap as far as seen; the panel size and frames per panel are the app's own settings, so the next recording is through the app window

**Picked up in.** the app window

## D70 · EQ mode: no meridian flip under the hand-over

Tags: night. Status: open. Was row 91 of the old table.

**Item.** EQ mode: no meridian flip under the hand-over. 2026-12-20: 11 minutes of tracking across the meridian indoors showed nothing (no flags, no events); a flip, if the mount does one, is further out, and an EQ goto from home turned the RA axle 270 degrees the long way (a later goto went the short way), the reason unknown. The flip is the stock imager's (`MeridianFlip`, settings `merid_*`); with the hand-over on it does not stack, and Freestar has nothing for it

2026-12-26 on the sky (`validation/eq-night-2026-12-26.md`): M45 was tracked and stacked from before the meridian to about 3 hours past it in EQ with no flip, no limit and no events, so west-of-meridian tracking needs none that far.

**Deferred.** 2026-12-20

**Why.** what the mount does at the meridian (stops tracking, raises a flag, or runs on into the wedge) is unknown, and the recalibration after a flip needs a solve. Until then: keep EQ stacks clear of the meridian, or watch one crossing with the owner present

**Picked up in.** the first EQ night (`validation/night-tests.md`), then a design; blocks long unattended EQ stacks

## D71 · The guider raises no limit alerts

Tags: night. Status: open. Was row 92 of the old table.

**Item.** The guider raises no limit alerts. Stock's reads the flags `R` `r` `l` `L` in `:GU#` every few seconds and raises alerts 532, 533, 540 and 541 (`daemons/guider/spec/guider/mount-serial-commands.md` R16)

**Deferred.** 2026-12-20

**Why.** the meaning of the flags is only inferred; none has been seen

**Picked up in.** log the status letters on the first EQ night, then add the watcher

## D73 · Busy and conflict answers that differ from stock's

Tags: owner. Status: partly done. Was row 136 of the old table.

**Item.** Busy and conflict answers that differ from stock's

**Deferred.** 2026-12-21

**Why.** A stock boot (2026-12-21) answered: a second `start_create_dark` 268 `operation is in progress` (now ours too, with a second `start_auto_focuse`, which the spec lists the same); `start_create_dark` during a star view 524 `function conflict` (now ours too, in the front: BUILT); `iscope_start_stack` during a dark run 0 (stock starts the stack, and its `Initialise` runs an autofocus that moves the focuser, and the dark fails 550; ours answers 203, kept on purpose); `iscope_match_target_name` in a star view with no pending target 0 `{original_name: Unknown, matched_name: Unknown, changed: false}` (ours: the front passes it to stock, which has no view under the hand-over, so 100).

**Picked up in.** A second `iscope_start_stack` while stock's `Initialise` is still making its dark answers 0 (also a third, `restart` false); stock's 259 is for a stack that is running, which needs the dark and an autofocus to finish first (not run: it adds a master to the dark library and moves the focuser), so ours stays on the spec's word. Pick up `iscope_match_target_name` once the matching rule is known (a pending target name would show it; needs a night or a goto by name on a stock boot).

## D74 · Mosaic v1 differs from stock's (events, estimated hours, live canvas, EQ)

Tags: night, host. Status: open. Was row 139 of the old table.

**Item.** 2026-12-21: mosaic v1 is built (a plan of centers, a compositor) but is not stock's: no `mosaic_round`/`progress` fields on `Stack` events, no `Setting` `estimated_hours`, no live canvas that grows while it runs, no EQ-mode path, no use of the app's exposure setting (10 s), tile folders of an older larger run are joined too, and no JPG of the canvas at stock's size. Picked up when the app is run against it: the first step is to start a mosaic from the app and see what its screen needs.

## D76 · Mosaic: tile backgrounds beyond a constant; the heater setting

Tags: host. Status: partly done. Was row 141 of the old table.

**Item.** 2026-12-22 mosaic: match the tiles' backgrounds beyond a constant per tile (DONE 2026-12-22 for the constant: each tile's median is shifted to the first tile's, host-tested, not yet seen on a picture; a gradient across a tile, from haze or the horizon, still shows as a step); stars are smeared in a stack by the solver-pose-only registration (see the stack quality row above); the heater setting is off after every reboot (DECIDED by the owner 2026-12-22: it stays that way, so the battery is not drained unless the user asks for the heater; nothing to build)

Night 2026-12-22: an 8 tile mosaic showed no background step between tiles (through tree branches, so a gradient case is still unseen).

**2026-12-29.** The app's time estimate (`set_setting mosaic`) got 318 from stock under the hand-over; the front answers it now (seen on the unit through the front). `mosaic_round` and `progress` are left until the app's mosaic screen is seen: one filtered log of a stock run is all there is, and the spec has neither field.

**Deferred.** 2026-12-22

**Why.** seen in the first mosaic picture

**Picked up in.** when a mosaic is wanted for a picture and not a test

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

## D83 · Tracking drifts on some fields

Tags: night. Status: open.

**Item.** On the M35 field a stack began with stars drifting about 20 pixels per 10 s frame, mostly along altitude, for two minutes; later readings were 2 to 6 pixels (one 26). The Double Cluster field, minutes apart, was 0 to 2 (release 863, `validation/night-2026-12-22.md`). The tracking is the mount firmware's; whether stock shows the same is not known.

Again the same night: M81 0 to 1 pixel per 10 s over three minutes; M35 2 to 5 pixels and then, within the same three minutes, 20 to 36 pixels, in azimuth, with the stars visibly drawn out and no command sent to the guider.

**Deferred.** 2026-12-23

**Why.** seen on one field on one night

**Picked up in.** a night with a stock boot: the same field, the drift between sub-frames compared

Measured 2026-12-23 (`docs/validation/night-2026-12-22.md`): on M35 a smooth swing of period 12 to 14 minutes, on M81 a steady 0.2 px/s. Next: the same field twice an hour apart, and the stock imager on the same field, to tell the drive from ours.

2026-12-30, EQ on an aligned wedge (`docs/validation/night-2026-12-30.md`): 10 s frames of an M45 mosaic trailed 15 to 30" off and on, in changing directions, with little net drift. A 10 minute stack on the same field right after (55 frames) did not show it again (3.4 half-resolution pixels at most).

## D86 · Signed update packages from the prebuilt-image build

Tags: host, owner. Status: open.

**Item.** The prebuilt images cannot be updated with `freestar install` by the person who downloads them.

**Deferred.** 2026-12-24

**Why.** a tryer's image trusts only the owner's release key, so they cannot sign updates; CI could publish signed packages, but the private key would have to be a GitHub secret

**Picked up in.** `.github/workflows/images.yml`, once someone besides the owner runs a prebuilt build (design `superpowers/specs/2026-12-24-ci-images-design.md`)

## D87 · Calibration frames: the automatic run as a wheel sequence

Tags: indoors, owner. Status: partly done.

**Item.** Left out of the bias and flat work of 2026-12-24: (1) the app's automatic `start_create_calib_frame` (no `type`) is a flat for the filter in place; stock's automatic kind is not known in detail, and a sequence run by the front (close the wheel, bias, open it, flat) would make both from one press; (2) DONE 2026-12-24: `freestar-stack --flat FILE [--bias FILE]`, run on 42 saved sub-frames (`validation/calib-frames-on-unit.md`); (3) DONE 2026-12-27, host-tested: the hot-pixel map (`start_create_hpc`, event `CreateHPC`). Run on a unit 2026-12-27 (`validation/calib-frames-on-unit.md`); a stack filling the pixels was seen on replayed frames (`validation/replay-on-unit.md`); DONE 2026-12-28: the cut-off set from darks at two sensor temperatures, lowered from 1000 to 500 DN.

**Deferred.** 2026-12-24

**Why.** the stack daemon does not move the wheel (the front does, as for a dark), and what the app shows during an automatic run has not been recorded; the live stack is where the flat is needed first

**Picked up in.** (1) needs an app run of the calibration screen first (`superpowers/specs/2026-12-24-calib-frames-design.md`)

## D90 · A stack outlives the front's plan: the stack daemon is given an end time and stops itself

Tags: host, indoors. Status: partly done.

**Done, host-tested (2026-12-27).** A plan gives each stack `until` (a minute past its window, stacking time or dawn) and `freestar-stackd` saves and ends the stack then. Seen on the unit indoors (release 1000): a stack given `until`, sent straight to `stackd`, ended and saved by itself about 13 s later (frames of about 3.5 s, then the save). **Left:** a real plan cut off by a front restart. The arm still stays where it is.

**Item.** A front restart (a crash, or `handover.sh record on|off`) ends a running plan without a word, and `freestar-stackd` stacks on past the item's window and past dawn. First step: the front gives the stack daemon an end time (the window's end or dawn) when it starts the stack, and the stack daemon stops itself. This does not park the arm; that waits on the sequencer moving out of the front.

**Deferred.** 2026-12-26

**Why.** found by reading, in the architectural review (A2); no code was changed in that review

**Picked up in.** `daemons/front/src/plan.rs` and `daemons/imaging/src/stackd.rs`; host tests, then seen on the unit indoors. Evidence: `docs/validation/architecture-review-2026-12-25.md` (A2).

## D92 · A dither step once moved the mount 4.4 degrees in RA

Tags: night. Status: open.

**Item.** On the wedge, the first dither step of a stack asked `scope_fine_move` for speed -7.29, 8.20 (1 s); Dec moved 135" as asked, RA 15930". The later steps and direct calls after another goto were normal. A guess, not shown: the `:Rvr` rate did not take and the timed move ran at the last slew's speed.

Later that night: 16 goto-then-move trials and a 45-minute dithered stack on build 965, which ends the dithering on a stray, showed no repeat.

2026-12-30: the mount ignores a new rate while a timed move is running, and the next `:MT` runs at the old rate (`../validation/guider-on-unit.md`). That fits the size of the stray. What was running that night is not known: the guider's requests in the ten minutes before show no timed or speed move, and the serial bytes are not logged. Read in the code, not tried: `scope_axis_rate` (`axis.rs`) re-sends rate and move while running, so a changed rate would not take until the axis is stopped; the joystick sends the same shape, as stock does.

A lead, not tried: 8.5 minutes before the stray, opening the arm sent `:R9#` `:Mn#` `:Q#` (`scope_move_to_horizon`); then came three gotos, and the stray step held the first `:Rvr` since. Mount firmware 2.3.9 (`:GV#`). Try `:R9#` then a slow `:Rvr` and `:MT` on the base, with and without the move and stop between, and after a goto. Tried the same day, base, no move between: `:R9#`, 1 s, `:Rvr4#` `:MTe01#` moved 66", so `:R9#` alone does not block the next rate. Nor after the arm actually opened (`:R9#` `:Mn#` `:Q#`): the first `:Rvr4#` on the base moved 63" in 1 s. Left of that night's sequence: the gotos (needs the sky), and tracking on. Then, with a goto indoors (`../validation/guider-on-unit.md`): after opening the arm and a goto, a bare `:MT` moved the base 4.34 degrees, and a rate command split by a 150 ms pause is dropped. So one lost `:Rvr` explains the size of the stray; why it was lost that night is not known (the guider writes each command in one write). Guard built and seen on the unit (2026-12-30): the guider sends `:Rvr1.00#` `:Rvd1.00#` once the opened arm is idle. Not covered: an aborted opening, and the other top-rate users (joystick level 1, `scope_move_left_by_angle`, `scope_move`). Gotos still slew fast with it.

**Deferred.** 2026-12-26

**Why.** seen once; not reproduced that night

**Picked up in.** `daemons/guider/src/methods.rs` (`scope_fine_move`) with a serial trace of a stack's first step on the unit; the front could also stop dithering when a step moves far more than asked. Evidence: `docs/validation/eq-night-2026-12-26.md`.

## D94 · Star autofocus gives up on sparse fields (NGC 2903, M 97)

Tags: night, host. Status: open.

**Item.** In a view plan with autofocus on, the sweep ended `no star is detected` on NGC 2903 and on M97: fewer than 3 positions had the 5 measurable stars `focus::measure` asks for. The focus stayed where it was, and NGC 2903 then stacked 157 frames with none dropped.

2026-12-30: stars per short position, by field: NGC 2903 1 to 4, M42 2 to 4, M51 0 to 4, M101 3 to 4, M3 3, M74 1 to 4, M97 3 to 4. A nebula (M42) is short too, so it is not only galaxy fields.

**Deferred.** 2026-12-27

**Why.** harmless that night; how many stars each position had is not logged, and what stock does on the same fields is not known

**Picked up in.** `daemons/imaging/src/focus.rs` (`measure`, `MIN_STARS`) and the sweep's exposure in `stackd.rs`: log the star count per position first. Evidence: `docs/validation/eq-night-2026-12-26.md`.

## D99 · A USB-C Ethernet adapter (the app's Interface mode: Ethernet, `typec_mode`)

Tags: host, indoors. Status: open.

**Item.** The app's "Interface mode" switch (Transfer or Ethernet) puts the unit on a wired network through a USB-C Ethernet adapter with its own power. Under Freestar it does nothing: the switch sends `set_setting {"typec_mode": "net"}`, which goes to the stock imager, and the port never becomes a USB host. Three parts: (1) the kernel: stock 10.03's kernel forces the port's controller to host (`dwc3 ...: Force mode: HOST`); the kernel built from public source has no such step, and a write of `host` to the controller's debugfs `mode` changes nothing there; (2) a daemon that owns `typec_mode` (get and set, applied at boot) and takes the file-transfer gadget away while the port is a host; (3) nothing for the address: `dhcpcd` takes the new interface by itself on stock, and Freestar runs it the same way.

**Deferred.** 2026-12-28

**Why.** found on a contributor's units while looking for a way round a poor Wi-Fi link; it needs a change to the kernel build

**Picked up in.** the dwc3 role code of the kernel build (`tools/kernel/`) or a device-tree choice, then `daemons/system` for the setting. Evidence and the working case on stock: `docs/validation/usb-ethernet.md`.

## D100 · App checks under the hand-over: photo, recording and zoom on the newer video path, the focus box, the stack sliders

Tags: day, night, owner. Status: open.

**Item.** Run from the app with the hand-over on and look: a photo, a recording and zoom in the views that are now hardware-encoded video, the autofocus focus box (it was drawn in the upper left corner in 2026-12-18's comparisons), and the stacked picture's sliders.

**Deferred.** 2026-12-29

**Why.** stage 4 closed on the plan's proofs; these go past them

**Picked up in.** an app session with the owner; the sliders need a clear night.

## D102 · freestar-optics: minor review findings

**Deferred.** 2026-12-29

**Why.** Each is narrow and none moves a motor out of its travel. Left for after the first run on a unit.

- At boot and hand-over on, stock and `freestar-opticsd` may both drive the wheel to 1 at about the same time.
- Nothing drives the wheel channels low if the daemon dies in a drive and cannot be restarted (an `ExecStopPost` would).
- A daemon restart during a dark run opens the wheel; the master is not checked against it.
- A focuser stop during backlash pulses saves the new direction with the backlash only partly taken up (no backlash is set on the S50 seen).

**Picked up in.** `daemons/optics`.

## D103 · The app's Mark button (object labels on the picture)

Tags: night, owner. Status: open.

**Item.** On the stargazing screen the app has a "Mark" button, which on stock labels the known objects on the picture. Under the hand-over it does nothing (seen 2026-12-30). The stack reports `can_annotate`, but the annotation requests are not routed to our daemons: they go to the stock imager, which has no camera and never saw our picture. Which requests the button sends has not been read.

2026-12-31, recorded: the album's Mark button sends `get_annotate_result {"file_path": "MyWorks/..."}`. The front passes it to stock, which answered 220 for our stacks because they had no SIP terms; with zero terms (now written) stock labeled a copy of our M81 stack correctly (M81, M82), running `plot-constellations_my` (NGC, bright stars, constellations). BUILT the same day (`docs/superpowers/specs/2026-12-31-annotate-design.md`): `freestar-stackd` answers it under the hand-over with OpenNGC objects. Installed and seen working from the app's album the same day. Bright stars added the same day (HYG); stock gave no constellation lines on any picture compared, so none are built. The live screen's button was recorded indoors the same day (`get_annotate_result {"img_id": 65535}`, on a stack with `register: identity`) and BUILT: the live stack's picture is labeled. Open: seen on the screen with a solved stack, which needs the sky.

**Deferred.** 2026-12-30

**Why.** a feature of its own, not built yet

**Picked up in.** record what the button sends (`handover.sh record on`; it restarts the front, so not during a run), then a design. Our stacks are already plate solved, which places the labels.

## D104 · The mount stood still after a goto

Tags: night. Status: open.

**Item.** 2026-12-30, build 38, EQ, a view plan: the goto to M97 ended normally, the solve synced and a 1 s goto followed, then the autofocus ran. The stack's first frames, from about a minute after that goto, show the stars moving at the sky's full rate: the mount was not following. From the ninth frame (about two minutes after the goto) it tracked and stayed on. No request between changed the tracking state, and no other item of the night did this (M74, M76, M45 and M35 tracked from their first frame).

**Deferred.** 2026-12-30

**Why.** seen once; the cause is not known (tracking off, or an axis that did not move)

**Picked up in.** `daemons/guider`: log the mount's status letters when a goto ends and a little after; a stack's start could check that the mount reports tracking. Frames to look at: the unit's `MyWorks/M97_sub`.

## D105 · A mosaic and a view plan from the app's screens

Tags: night, owner. Status: open.

**Item.** Stage 5 closed with view plans and a mosaic seen on the sky only when a test client sent what the app sends. The app's plan screen and mosaic
screen have not driven them under the hand-over, so its requests and what it shows of the progress are unchecked.

**Deferred.** 2026-12-31

**Why.** needs the owner, the app and the sky

**Picked up in.** a night with the app: make a short plan and a small mosaic from its screens, the session recorder on (`handover.sh record on`), and
compare with `docs/validation/night-2026-12-30.md`.


## D106 · Wedge mode: fine moves on the tracking axis are not what was asked

Tags: indoors, night. Status: open.

**Item.** With tracking on in wedge mode the mount does not add a `:MT` move to the right ascension motor's tracking: at 1x sidereal and above an
`e` move gives x - 1 and a `w` move -(x + 1). `scope_fine_move` sends such moves (as stock does), so a dither or a correction of s seconds on that
axis lands about 2 x 15" x s off what was asked (east short, west long). In alt-az the same happens below 1x, where `w` goes east.
`scope_axis_rate` on the tracking axis in wedge mode is affected the same way. The joystick was not looked at.

Done 2026-12-31, host-tested: `scope_fine_move` runs the RA part as a pulse does. Left: seen on the sky; `scope_axis_rate` and the joystick
with tracking on are unchanged.

**Deferred.** 2026-12-31

**Why.** found while measuring for Alpaca pulse guiding, which compensates for it itself; dithers only need to differ, so no night was lost

**Picked up in.** `daemons/guider/src/methods.rs` (`scope_fine_move`), `axis.rs`; reuse `pulse.rs`'s rule. Evidence: `docs/validation/pulse-guide-on-unit.md`.

## D107 · Alpaca server: the minor findings of the stage 1 review

Tags: indoors, host. Status: open.

**Item.** Left from the review of stage 1 (2026-12-31), none of which moves the mount wrongly:
- A hung guider queues requests, 5 s each; after a guider restart the first request fails once.
- 16 idle connections lock everyone out for up to 30 s; no write timeout.
- ASCOM: `Tracking` may read false during a slew; an `Unpark` right after `Park` may get 203; an aborted or failed synchronous slew returns success.
- At start, stock's switch left on turns ours on even if the user turned ours off meanwhile.
- A daemon that dies during `MoveAxis` leaves tracking off (the guider ends the rate).
- `Unpark` opens the arm with no Sun check, as the app's does.
- `handover.sh on` does not check that `freestar-alpaca` is up.
- Same-direction pulses add up without a limit (each timed move is capped at 99 s); a write error on the second motor leaves the first marked active.

**Picked up in** stage 2 of the Alpaca plan, or with ConformU's findings. **Evidence:** `daemons/alpaca/`, `daemons/guider/src/pulse.rs`.

## D108 · Alpaca stage 1: the checks not yet made

Tags: indoors, night, owner. Status: open.

**Item.** Stellarium (the owner drives it), ConformU indoors (it slews; a download to agree first), and under stars the smallest pulse the
optics see and the backlash in each direction (100, 500, 2000 ms), and alt-az.

**Picked up in** Task 6 of `docs/superpowers/plans/2026-12-31-alpaca-stage1.md`. **Evidence:** `docs/validation/alpaca-on-unit.md`.

## D109 · Alpaca camera: known limits

Tags: host, indoors. Status: open.

**Item.** Between the steps of
an app stack start (wheel, dark, autofocus, stack) or plan the camera is free, so an Alpaca exposure can take it and the app's step fails.
From the stage 2 review, also: an app batch answered busy gets separate replies, not an array (as the goto busy answer does); the app can
still move the wheel and focuser during an Alpaca exposure; a dead stock imager reads "the guider does not answer" on the heater and
temperature; 16 connections in all may be short for several clients on five devices.

**Picked up in** `daemons/alpaca/src/camera.rs` and `daemons/front/src/backend.rs`. **Evidence:** reading the code. The doubled exposure time first listed here was wrong: on the unit (2026-12-31) an exposure takes its time
plus about 1.5 s.

## D110 · Declination play of about 10 arcmin: small pulses and dithers do nothing

Tags: night, indoors. Status: open.

**Item.** Seen 2026-12-31 through Alpaca on a wedge: 3 arcmin steps stop moving the field for several steps. Dithering in declination cannot work like this; dithering in RA only may. Not compared with stock, not tried with the tube balanced the other way.

Measured again 2026-12-31 with fine moves and a solve after each 3 arcmin step: after a reversal the field moves less than a step at first and then
not at all for three to four steps, about 14 arcmin lost, both ways.

**Picked up in** `daemons/guider` (a backlash step after a reversal) or in client settings. **Evidence:** `docs/validation/alpaca-on-unit.md`.

## D111 · Alpaca `MoveAxis` direction on the RA axis may be reversed for N.I.N.A.

Tags: indoors, night. Status: open.

**Item.** A positive primary axis rate moved toward decreasing right ascension, and PINS's alignment set to move east moved that way too. Check the ASCOM convention and the stock guider's sign.

Done 2026-12-31, host-tested: N.I.N.A.'s East button sends a positive rate, so the Alpaca server now negates the primary axis on a wedge.
Left: seen on the unit; alt-az is unchanged and unchecked.

**Picked up in** `daemons/alpaca/src/telescope.rs`. **Evidence:** seen on the unit 2026-12-31.

## D112 · PINS autofocus does not finish on the Seestar

Tags: night. Status: partly done.

**Item.** Worked around 2026-12-31: with the autofocus step at 10 and 10 s exposures, a run completed. The cause is in PINS, not in our
devices: `StarDetectionResult.AverageHFR` starts as `double.NaN` there (upstream N.I.N.A. has no initializer, so 0). A frame with no
detected stars then measures NaN; the farthest-out point sorts last, the trend fit's minimum search picks it, nothing compares greater, and
the run ends as "not enough spread points", which logs only "did not complete successfully". Read from the code and replayed on the logged
values; the NaN itself was not seen (the log level hides it). A step of 50 or 20 put the first frames where no star was detected.

**Left.** Report it to PINS (the owner's call).

**Picked up in** PINS, `NINA.Image/ImageAnalysis/IStarDetection.cs`. **Evidence:** `docs/validation/alpaca-on-unit.md`.

## D113 · The app's polar alignment read near zero where N.I.N.A. found a large error

Tags: night. Status: open.

**Item.** After an alignment the app reported as good, a three-solve fit and later N.I.N.A. found the wedge altitude well off. The wedge may have moved in between. Check our front's calculation against a fit on the same night.

**Picked up in** the front's polar alignment. **Evidence:** seen on the unit 2026-12-31.
