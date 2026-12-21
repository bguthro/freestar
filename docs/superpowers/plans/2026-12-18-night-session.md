# Night session plan (autonomous run)

Started by the owner saying "start the nighttime session". Written 2026-12-18 after release 642 was installed. This is the order of work, the stop rules and what is
owed to the owner. It names no site: positions come from the unit, never from here.

## Owner's approvals for this session (2026-12-18)

Slews to any sky target (never toward or near the Sun); the unit left outside unattended until astronomical dawn; one 60 s strace window on the stock imager; builds and
release installs as needed, one release at a time, with reboot, park and reopen to the horizon; one app window with the owner, at a time the owner names. The
4x rate measure is skipped (the owner judged it fine). Park, reboot and shutdown stay within these limits; `popen` and `format_emmc` are never sent.

## Stop rules (always on)

- **Dawn:** stop and park at astronomical dawn (`get_night_events`); never start a slew in the last 20 minutes.
- **Battery:** below 20 percent, park and stop. Check every 30 minutes and before each install.
- **Sun:** every goto is checked against the Sun first; the guider's own refusal stays on. Any mount error, any unexpected motion: stop, park, record.
- **Cloud:** "stars visible" means a 2 s star-view frame gives at least 15 extracted stars (`freestar-solve`). If not: stop exposing work, leave the mount where it is, check
  again every 10 minutes (`ScheduleWakeup`, 600 s), and resume the phase it was in when stars come back. Repeat until dawn.
- **Installs:** only from a clean committed tree, one at a time, `out/p3i/zImage`; after each install wait for `test_connection`, reopen the arm, check the hand-over state.
- **Privacy and clean room:** no site values in the repo, logs or commits; frames and recordings stay out of the repo and are deleted locally; method and event names only from recordings.
- **Unit hygiene:** delete only my own exact test files on the unit; stop only processes I started, by pid; strace once, at most 60 s, then restart the imager and see
  `sendSensorData` lines return.

## Phase 0: preflight (about 10 minutes)

Clean tree on main; `freestar status` shows 642; battery and disk (album partition) fine; `get_night_events` (dusk, dawn, Moon rise, phase and altitude: decides phase 4's
target); scope outside, arm open; hand-over state; stars-visible test above. Create `docs/validation/night-2026-12-18.md` and a session log in the git-ignored `.superpowers/sdd/`.

## Phase 1: stock up, read only, no mount motion beyond one slew to a field

1. Slew to a star field (a dense Milky Way field if up, else a rich field above 40 degrees), track.
2. Header words with the wheel at IRCUT, at the light-pollution filter and closed (night test 3, condition e; the frame counter is known): `tools/validation/night_run.py headers`.
3. A stock 10 s stack as the reference (stock's frame count, solves, events).

## Phase 2: the one strace window (hand-over off, stock boot)

One 60 s window with the live-view filter set (`-f -tt -s 32 -e trace=ioctl,openat,mmap,read,write,close`): star view, then a stack past `Initialise` (dither, tracking,
how a long frame period is set). The private `'V'` 0xc6 payload prints as a pointer; record that and keep it deferred (it needs a driver-side print, which is a module change
and is not done at runtime). Restore the imager and confirm the compass lines. Raw output stays in the job scratch directory.

## Phase 3: hand-over on, my signed test client (the app disconnected)

Run in this order, each with a result line in the validation note:
1. **Live stack on stars** through the front (`app_session.py --steps connect,status,view,stack,events`): events, merged `get_view_state`, frames solved and stacked, the saved `.jpg`/`.fit` names.
2. **Solves:** 2 s single frames (dense field and sparse), seeded against blind timing (open items of night test 2).
3. **Goto:** a normal goto and the whole-sky fallback (a far-off start azimuth, release 585 path), centering error, time.
4. **Auto-focus** through the front on stars: the sweep, the graph events, the final position, the focus box center.
5. **Moon** (`solar_sys`): goto the Moon if it is up and well clear of the Sun, run the view, check exposure and gain control, the frame rate with the hardware encoder, stock-like state.
6. **Star and Moon stream rate** with the hardware encoder (viewd's per-100-pictures log): answers whether Moon needs the shared-memory path.
7. **View plan:** two items, one with the LP filter, one window still in the future; stack stages inside the plan, `Target` and `ViewPlan` completion states, park at the end with `viewplan_gohome`.
8. **Mosaic:** hand-over off, `handover.sh record on`, a 2 x 2 mosaic driven by my client with the app's request shape, run long enough to reach a panel change (the 17 minute run did not); keep names only. Then hand-over on and the same under Freestar.
9. **First photo dark after a view start**, and stock photos about 20 percent sharper: one photo each way, compare.

## Phase 4: the owner's window (one, 20 to 30 minutes, a time they name)

I stop sky work in a safe state (tracking on a good field, stack running), tell the owner in the session, and hand over a checklist: the stacked picture and the brightness,
contrast and saturation sliders (DBE), photo, recording, zoom 2x and 4x, the focus box in scenery auto-focus, star-mode auto-focus, smart track, a goto from the app, a
mosaic from the app. The app is connected only in this window. I read the unit's events and the front's counters while they work and note what they say.

## Phase 5: findings and the deferred list (the rest of the night)

When phases 1 to 4 are done, or while waiting out clouds: go to `docs/research/deferred.md` and pick what the sky can settle (the mosaic and plan gaps, planet mode only as
far as stock's start is known, star-mode saturation, the focus box, `plan_target_af`, the `.jpg` beside stack `.fit`, light-pollution filter request, anything the earlier
phases turn up). Each fix: a failing test first, a clean build, one install, then the same check on the sky. Every deferral or finding goes into `deferred.md` with the date.
No more than one install per hour of dark, and none while a goto or stack is mid-run unless that run is the thing being fixed.

## Close-out (at dawn or on a stop rule)

Stop views and stacks; park (the owner's approval covers it); restore the unit to the hand-over state it started in; delete my test files on the unit and local frames; update
`night-2026-12-18.md`, `night-tests.md` (move done tests to Done), `STATUS.md` (installed release, blocked-on list, "Last updated") and `deferred.md`; commit and push to main
with the trailers; final report: what was done, where it lives, what is open, what I need from the owner.
