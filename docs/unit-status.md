# The maintainer's unit

What is installed on the maintainer's own S50 and what is still to be checked there. This is one scope's state, not the project's: the
project's state is in [`STATUS.md`](STATUS.md). Updated with each install. **Last updated: 2026-12-21.**

## What is installed

**Release 0.3.1-787-g49f29ec**, installed 2026-12-22 (previous 784, 780, 773; after the reboot the hand-over was on, the wheel open at position 1, stock answering). Every earlier release is
listed, with what it changed and what was seen, in [`release-history.md`](release-history.md).

Solver tiles `n8-0009`, `n8-0017` and `n8-0276` were replaced 2026-12-20 with epoch-corrected builds (the old files are beside them as
`.npz.bak` in `/boot/Image/freestar/solver/`).

What 787 adds to 784: the stack daemon makes a mosaic's picture (method `compose_mosaic`), because the front runs as `pi` and cannot write the album. Seen on the sky: a mosaic of 8 centers (scale 1.5) stacked 48 frames and composed itself.
What 784 adds to 773: the app's mosaic (a star view start with `mosaic` enabled) runs as a plan of centers, 4 frames of 10 s at each in `MyWorks/<name>_tile_<n>`, and `freestar-mosaic` joins the tiles into `MyWorks/<name>_mosaic/` when the plan ends. Seen: shape checks control 25 checked, 0 problems (on 780; not re-run on 784, the front's two client slots were busy); the new command is installed; the compositor joined two real stacks on the Mac. Seen on the sky with 787 (see its note). Not seen: the app's own mosaic screen. Open check: start a mosaic from the app and look at its screen.
What 773 adds to 769: each boot prunes `/home/pi/freestar/journal` to this boot's machine id and the two newest others. Fourteen directories (201 MB) from a day of installs had left p5 at 86% and the stock imager refused a stack (`Initialise` `disk is full`, 208); after deleting the old ones by hand and installing 773, p5 is at 47% with two directories. Seen: shape checks as before (control 25, 0 problems; guider 43, the two known). Not yet seen: the prune acting on its own (it has had one old directory to keep so far; it needs a few more installs).
What 769 adds to 751: the guider's `scope_sync` sets the mount's azimuth (`:SZ`) when the solved place says it is 2 degrees or more off (alt-az, with a site; not mid-movement, below the horizon, near the zenith, with an unset clock, or when the mount's altitude disagrees). Seen on the sky, after a reboot with nothing sent by hand: the first sync of a star goto set a large correction (the journal line gives its size), 3 s tracking-on frames had a round star (8 by 8 px, sigma 2.1 and 1.9; about 30 px before), and the Moon button completed in 25 s with the whole disc centered (75 s earlier). The first star goto (Aldebaran, 12 degrees from the Moon) ended `solve failed` (251); a second, to Alpheratz away from the Moon, converged in three rounds and 42 s. Open: the Moon at higher altitude.
What 751 adds to 747: nothing the app sees. It follows a review of the event work: the front sends `Initialise` and the Moon `AutoFocus fail` with their members in the order it used before the events crate, the camera builds `get_view_state`'s scenery View from the same constructor as the event, and the guider's text is pinned by a test. Seen: `spec_shapes.py control` 25 checked, 0 problems; guider 43 checked, the same two stock-behavior problems; a star view and a scenery view start and stop with the same events as before and a scenery `get_view_state` with `cam_id`, `manual_exp`, `timelapse` and no `Event` or `route`; hand-over on, wheel 1, focuser 1563. Not run on the unit: `Initialise` and the Moon `AutoFocus` event (a stack start and a Moon goto), which a host test pins.
What 747 adds to 743: nothing the app sees, except that a `CalibrationDataFlipped` event now carries `Mount` (the spec requires it). The guider and the updater build their events through the `freestar-events` crate too, so every daemon does. Seen: `spec_shapes.py control` 25 checked, 0 problems; `spec_shapes.py guider` 43 checked, the same two stock-behavior problems as before and no new one; a park sent `ScopeHome working` and `ScopeHome complete`; the updater's greeting on 4350 is the `Version` event; hand-over on, wheel 1, focuser 1563. Guiding events were not run (host tests only). Open check: the app run, to see the events as the app shows them.
What 743 adds to 740: nothing the app sees. The stack daemon and the front now build their events through the `freestar-events` crate too. Seen: `spec_shapes.py control` 25 checked, 0 problems; a star view's start and stop events as before; a dark run started (0), a second start answered 268, the stop answered 0 in 0.1 s with `DarkLibrary cancel`, the restart answered 0 in 0.4 s; the wheel back at 1, the focuser at 1563. Goto and plan events were not run on the unit (host tests only).
What 740 adds to 734: nothing the app sees. The view daemon now builds its events through the new `freestar-events` crate (the first step of the event-system work). Seen: `spec_shapes.py control` 25 checked, 0 problems; a star view's start gave `View working, ContinuousExposure working` and its stop `ContinuousExposure cancel, View cancel, Setting, View cancel`, as before; the wheel stayed at 1 and the focuser at 1563.
What 734 adds to 731: a `start_create_dark` while a view works is refused with 524 `function conflict`, as stock does (the front asks the view daemon). Seen: with a star view running the dark answered 524 in 0.1 s and the view stayed `working`; with no view it ran and stopped as before; the dark library stayed at 12 files; `spec_shapes.py control` came out clean (25 samples, 0 problems).
What 731 adds to 729: a dark, exposure or focus run lets go of the camera when it ends, and a stop cuts it at once. Before, the connection stayed open: a stop took 6.8 s, the next dark start 31 s, and a view start right after a dark would have waited the same. Seen: stop 0.1 s, restart 1.2 s, a view started 1.3 s after a cancelled dark, through the front as the app goes; the dark library unchanged at 12 files. The open check on 729 (slow answer after `stop_create_dark`) is closed.
What 729 adds to 726: a stop of a running view sends stock's `Setting` event (the stack look: brightness, contrast, saturation, dbe_enable, read from stock's settings) between the two `View` cancels, and a second `start_create_dark` or `start_auto_focuse` answers 268 `operation is in progress`. Seen: the stop's events were `ContinuousExposure` cancel, `View` cancel (star), `Setting`, `View` cancel (none); a second dark start answered 268.
What 726 adds to 723: `iscope_stop_view` with a `stage` string (`AutoExp`, `DarkLibrary`, a made-up name) leaves the star view running, as the spec says; before, each ended it. Seen: all three answered 0 with no events and the view stayed `working`; a plain stop still ended it with the three cancel events. A second `iscope_start_stack` now answers 259 `stack is already running` (host-tested, not seen on the unit). Findings: `validation/spec-shapes-2026-12-21.md`.
What 723 adds to 719: `get_focuser_caps` is refused by the front (207) in both modes, not only by viewd under the hand-over. Seen: with the hand-over on and off, stock's pid and uptime unchanged. A stock-baseline session the same day (hand-over off then on, wheel closed first and reopened after each switch) is recorded in `validation/stock-baseline-2026-12-21.md`.

What 719 adds to 717: `freestar-logship.service` posts the whole journal to the owner's VictoriaLogs (address in `/home/pi/freestar/logship.url` on p5, which an install keeps; the file was written by hand on the unit and is not in the repo). Seen: kernel and daemon lines of the new boot found in Grafana (`{app="freestar", unit="..."}`); it started before Wi-Fi was up, logged "Network is unreachable" and backed off, then shipped once the network came; pointed at a dead address on purpose it backed off 5, 10, 20 s while `test_connection` and the hand-over carried on, and the real address was restored.

What 717 adds to 714: the view daemon answers `get_focuser_caps` with 207 under the hand-over, so stock never sees the request that aborted it (seen: four calls, the stock pid and uptime unchanged, no crash report); `freestar-keep-crashes.timer` copies each stock crash report to `/home/pi/freestar/crashes/` (seen on a made-up report: the manifest, the dump and the last 40 log lines, root only, from the next 30 s run; not yet seen on a real crash). The journal kept on p5 survived a second install: three boots are listed.

What 714 adds to 709: the journal is kept on p5 (`freestar-journal.service`), so an install no longer loses the old boots' logs (read them with `journalctl --file='/home/pi/freestar/journal/*/*.journal'`); the American-spelling sweep is in this release (it broke the x264 member name `analyse` in the first build, fixed). Seen: the boot before the install was listed.

What 709 adds to 704: the Moon button syncs the mount on a star field when the disc is not found around the computed place, then searches again (once per goto; host-tested on a simulated sky, not seen on the sky; design `docs/superpowers/specs/2026-12-21-moon-pointing-recovery-design.md`). The same release renames the code to American spelling (no behavior change).

What 704 adds to 701: a target name with punctuation ("Barnard's Galaxy", "Heart (IC 1805)") is a valid target and its FITS cards stay 80 columns (host-tested; not yet seen with a stack on the sky). Nothing else changed in code (docs only).

What 701 adds to 693: the app's Moon button (no coordinates) makes the front compute the Moon from the clock and the guider's site, slew there and center the disc (a 1 ms frame, `find_disc` in the stack daemon, a search in two rings, a map measured by two test moves); `save_frame` works in a Moon view. Host-tested on a simulated sky only. **Not seen on the sky:** after the reboot the mount's pointing was out by more than 4 degrees and the sky had hazed, so the disc was never found (`validation/night-2026-12-20.md`, last section). Open check: run the app's compass calibration, press Moon, and read the journal.

What 693 (seen on the sky 2026-12-20) adds to 680: a frame quality gate keeps frames with few stars, wide stars or trailed stars out of the live stack (`poor_quality` drops), and the sub-frames are saved by the app's two stack flags (stock now reports `save_discrete_frame` false and `save_discrete_ok_frame` true, so failed frames are not saved until the first is turned on; `docs/superpowers/specs/2026-12-20-frame-quality-gate-design.md`); a stop with nothing running sends `View none`, so an app left on a live screen can leave it. Open checks: a stack through a passing cloud or a tracking slip (drops, saved sub-frames, the three thresholds); leaving the Moon view in the app; the app's own Moon button still does not slew (the app sends no coordinates).

What 680 adds to 676 (seen on the sky 2026-12-20): a stack may be started for a target whose name has a space ("NGC 7000"); before it any app stack after a goto to such a target failed with a 207 (`validation/night-2026-12-20.md`).

What 676 adds to 669 (seen on the unit, indoors, alt-az): a goto checks tracking when it ends and asks for it if off, and is not over until the mount has cleared backlash, so a park sent straight after works (`validation/goto-on-unit.md`); on a wedge the axis-rate horizon guard stops either axis (host-tested only).

What 669 adds to 665 (seen on the sky 2026-12-20): a `.jpg` and `_thn.jpg` beside each stack, and the front waits up to 60 s for a stop that saves, where 8 s gave the app a 207.

What 665 adds to 662 (seen on the sky 2026-12-20: a plan with `plan_target_af` ran, and a focus in a sparse patch completed): the focus sweep skips positions with too few stars, and a view plan with `plan_target_af` focuses on each target before its stack.

What 662 adds to 657: the stack's plate solution has the right handedness (657 had two signs of the CD matrix wrong, found by comparing with stock's header; no file was written with it).

What 657 adds to 649: stacks carry the plate solution, filter, object and instrument cards, and sub-frames carry filter, object and instrument (host-tested; installed, booted and answering; a stack on stars is needed to see the new header on the unit).

What 649 adds to 646 (host-tested; on the unit it was seen to boot and answer, the plan fix needs a night): a view plan opens the filter wheel
after each item's stack, also when canceled, and a stack's `View` event reports the LP filter.

| Release | Installed | What it changed | Seen |
|---|---|---|---|
| 723 | 2026-12-21 | `get_focuser_caps` refused by the front in both modes | booted indoors, confirmed; refused with the hand-over on and off, stock unchanged |
| 726 | 2026-12-21 | A named `iscope_stop_view` stage leaves the view running; a second stack start is 259 | booted indoors, confirmed; three named stages kept the view working, a plain stop ended it; 259 host-tested only |
| 729 | 2026-12-21 | A view stop sends `Setting`; a second dark or focus run is 268 | booted indoors, confirmed; both seen on the unit; wheel reopened, focuser at its factory position 1563 |
| 731 | 2026-12-21 | A dark, exposure or focus run lets go of the camera when it ends; a stop cuts it | booted indoors, confirmed; stop 0.1 s, restart 1.2 s, view starts 1.3 s after a cancelled dark |
| 734 | 2026-12-21 | A dark during a view is refused with 524 | booted indoors, confirmed; 524 seen with a view running, the dark runs with none |
| 740 | 2026-12-21 | The view daemon builds its events through the events crate | parked indoors, installed, confirmed; shape check clean; view start and stop events unchanged |
| 743 | 2026-12-21 | The stack daemon and the front build their events through the events crate | parked indoors, installed, confirmed; shape check clean; view and dark sequences unchanged |
| 747 | 2026-12-21 | The guider and the updater build their events through the events crate; every daemon now does | parked indoors, installed, confirmed; both shape checks as before; park events and the updater greeting seen |
| 751 | 2026-12-21 | Review fixes: front member order restored, one scenery shape in the camera, guider text pinned | parked indoors, installed, confirmed; shape checks as before; star and scenery views seen |
| 769 | 2026-12-21 | `scope_sync` sets the mount's azimuth (`:SZ`) from a solved place | parked outdoors, installed, confirmed; shape checks as before (guider: the two known differences); a star goto's first sync corrected the azimuth, round stars with tracking on, the Moon button complete in 25 s |
| 787 | 2026-12-22 | The stack daemon composes the mosaic | parked, installed; a scale 1.5 mosaic of 8 centers ran on the sky and composed 48 frames |
| 784 | 2026-12-21 | The mosaic: a plan of centers and `freestar-mosaic` (780 had the first cut, 784 the review fixes) | parked, installed, confirmed (shape check run on 780 only); not run on the sky (hazy) |
| 773 | 2026-12-21 | The journal on p5 is pruned at boot to this boot's id and the two newest others | parked outdoors, installed, confirmed; two journal directories, p5 at 47%; shape checks as before |
| 719 | 2026-12-21 | `freestar-logship.service` (journal to VictoriaLogs, soft failure) | booted indoors, confirmed; lines in Grafana; dead server tested: no effect on the scope |
| 717 | 2026-12-21 | `get_focuser_caps` answered by viewd (207); stock crash reports kept on p5 | booted indoors, confirmed; stock survives the request; keeper copied a made-up report; journal lists 3 boots |
| 714 | 2026-12-21 | persistent journal on p5; spelling sweep (no behavior change) | booted indoors, confirmed; `findmnt` shows the bind, the previous boot is listed across the install |
| 709 | 2026-12-21 | Moon pointing recovery (sync on a star field after a failed disc search); center/centered spelling | booted indoors, confirmed, hand-over on, `test_connection` 0, wheel 1; the recovery NOT seen on the sky |
| 704 | 2026-12-21 | target names with punctuation; FITS cards quoted and kept to 80 columns | booted indoors, hand-over on, `test_connection` 0, wheel 1; a stack with such a name not yet run on the sky |
| 701 | 2026-12-20 | the Moon button computes the Moon and centers its disc; `save_frame` in a Moon view; the gate's spread 1.3 | the Moon button NOT seen on the sky (mount out of place after the reboot, haze); the 1.3 gate is host-tested |
| 693 | 2026-12-20 | frame quality gate; sub-frames saved by the stack flags; an idle stop sends `View none` | the gate dropped defocused frames (+200 steps: 2 dropped, +500: 4) and the save flags decided what was kept; an idle stop through the front sent `View cancel none` (2026-12-20) |
| 680 | 2026-12-20 | a target name may have a space | a stack for "NGC 7000" saved `Stacked_11_NGC 7000_...fit`, `.jpg` and thumbnail (2026-12-20) |
| 676 | 2026-12-20 | goto ends after backlash clearing, with a tracking check; wedge horizon guard (675 was the same without the first part and was on the unit for 15 minutes: it reported tracking off after a goto) | alt-az goto and an immediate park, indoors; EQ not run |
| 669 | 2026-12-20 | pictures beside each stack; longer wait for a saving stop | a stack on stars wrote the `.jpg` and `_thn.jpg`, and its stop took 13.1 s and answered 0 (2026-12-20) |
| 665 | 2026-12-19 | sparse-field focus sweep; plan_target_af | a plan with auto-focus ran, and a focus in a sparse patch completed (2026-12-20) |
| 662 | 2026-12-19 | the plate solution's CD matrix signs fixed | the header on the sky: the `CD` matrix gives 2.39 arcsec a pixel, `CRVAL` within 0.1 degrees of the target (2026-12-20) |
| 657 | 2026-12-19 | FITS header cards: the plate solution and names in stacks, names in sub-frames | the header's names and plate solution seen on the sky (2026-12-20) |
| 649 | 2026-12-19 | Plan wheel and LP flag fixes (above) | a plan with an LP item ran on the sky and the wheel read open afterwards (2026-12-20) |
| 646 | 2026-12-19 | A goto solves on 2 s frames, as stock does. The Moon view is an RTSP video (H.264 1080x1920, exposure held at 3 ms) | On the sky: M35 goto in haze, whole-sky recovery from a 6 h wrong sync in 49 s, a 75-minute M42 stack (458 of 459 frames, none dropped, memory flat, 29 C), a two-item plan, a mosaic start. The Moon's disc was never in frame. [`night-2026-12-18.md`](validation/night-2026-12-18.md) |
| 642 | 2026-12-18 | Encoder code-review fixes: a stalled client ends a stream, the frame ring is reserved and old ones swept, x264 fallback at the same size | 22.9 pictures a second at 1x |
| 639 | 2026-12-18 | Hardware H.264 encoder (Rockchip MPP, encoder-only, `os/mpp/`; x264 at 720x1280 remains the fallback). The scenery stream and recordings are 1080x1920 High profile, 23 pictures a second at 1x in daylight (stock 30; was 9). NEON color stage; camerad and viewd hand frames over in shared memory ([design](superpowers/specs/2026-12-18-camera-shm-handoff-design.md)). 2x and 4x keep stock's 536x960 and 264x480 | [`hardware-encoder-on-unit.md`](validation/hardware-encoder-on-unit.md). The app check of photo, recording and zoom is pending; the 4x shear on moving needles is in stock's recording too |
| 612 to 608 | 2026-12-18 | Scenery autofocus sends stock's `FocuserMove` pair per step and `AutoFocus` member; focus box center [540, 960]; stock-like contrast | seen on the unit; the owner's focus box check is open |
| 600 to 597 | 2026-12-17 | Moon mode first cut (`solar_sys`), with the app's manual exposure and gain | indoors only, until 646 |

Everything older (588 down to 319 and before) is in the history.

Open app checks (owner): photo, recording and zoom on 639 and later; the focus box; the stacked picture and DBE sliders; an app mosaic.

Installing and testing on the scope is standing practice, one release at a time.

## Still to check on this unit

- **EQ mode on the sky** (wedge aligned): stars staying put, a stack, tracking well past the meridian. The mechanical checks ran indoors 2026-12-20 (`validation/goto-on-unit.md`); the mount is back in alt-az mode, for the alt-az night work.

- **The app window** (the owner at the app, on a clear night): the stacked picture and DBE sliders (seen working 2026-12-20: live stack, DBE and a stop that saved; the owner could not tell by eye that it was stacking), photo and recording in the Moon view (star mode has none: its screens are Continuous capture, Live and Photometry),
  zoom 2x and 4x (scenery only), Photometry (not built), the focus box, smart track, an app goto, an app mosaic with its panel size set, and the Moon's exposure hold on a real disc
  (checklist in [`validation/night-2026-12-18.md`](validation/night-2026-12-18.md)).
- **A view plan with an LP item on release 649**, to see the wheel open after it (needs a night).
- Night tests still open: [`validation/night-tests.md`](validation/night-tests.md).
