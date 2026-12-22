# The guider sets the mount's azimuth when it is synced

Date 2026-12-21. For the owner's approval. Evidence: `docs/validation/night-2026-12-21.md`.

## Why

After every boot the mount's azimuth zero is arbitrary. On 2026-12-21 it was about half a turn off the sky: the mount tracked the wrong way
(stars trailed twice as long with tracking on as off), gotos landed far from their targets, and the Moon button failed three times. A star goto's
sync (`:Sr`, `:Sd`, `:CM#`) fixes the mount's RA/Dec near its target but never the azimuth zero, so it hid the error. One `:SZ%03d#` with the true
azimuth, sent by hand through the serial bridge, fixed all of it (tracking, a hinted solve, the Moon button). Stock sends `:SZ` itself with the
compass heading (spec R18 step 3) but only while the compass counts as calibrated (`cali` 0); it stayed 1 on this scope after four calibrations,
so stock is affected the same way. Our guider never sends `:SZ`.

## Goal and non-goals

Goal: after a believed plate solve reaches the guider as a sync, the mount's azimuth is right, with no compass and no change to the front.

Non-goals: the compass heading as a first guess (stock's way; `cali` was unusable here, add later if it earns its place); tilt (level) compensation;
setting the azimuth at boot, before any solve (nothing true is known yet); EQ mode (the azimuth is not used there).

## Approaches

1. **`scope_sync` becomes azimuth-aware in the guider (chosen).** The guider has the site, the clock and the ephemeris crate. Given the solved RA/Dec
   it computes the true azimuth and corrects the mount's zero before the usual sync. The front is unchanged: its whole-sky recovery already calls
   `scope_sync`. Bridge and other clients get it too. Cost: a documented side effect inside `scope_sync`.
2. **A plain `scope_set_azimuth` in the guider, decided by the front.** Keeps the guider a protocol layer, but the astronomy sits in two places and
   only the front benefits.
3. **Stock's way: the compass heading before a goto.** Faithful to the spec, but it needs `cali` 0 (not reachable here), couples the guider to the
   stock imager, and would not have fixed this scope.

## Design

New in `freestar-sun`: `horizontal(unix_secs, lat, lon, ra_hours, dec) -> (alt, az)`, the same maths as `altitude`, azimuth in degrees from
north through east (the convention the mount's `:GZ#` uses; seen on the unit). RA/Dec are of date, as the mount and the front use them; the mean
sidereal time it uses is good to about an arcminute.

In the guider's `scope_sync`, before the existing `:Sr`, `:Sd`, `:CM#`:

1. Skip all of this unless the mount is in alt-az mode, the site is known and the clock is valid (the same checks the Sun guard uses).
2. `true = horizontal(now, site, ra, dec)`; skip if the clock reads before late 2023 (never set), a movement is running, `true.alt` is at or below the horizon, or `true.alt` is within 10 degrees of the zenith; skip if the mount's `:GA#` altitude is more than 10 degrees from `true.alt` (a wrong clock or solve; added after the review) (azimuth is ill-conditioned there; a pose
   near the zenith hid this error on the night).
3. Read the mount's azimuth (`:GZ#`). `delta = wrap(true.az - mount.az)`; skip if `|delta|` is under 2 degrees (the sync that follows absorbs it).
4. Otherwise send `:SZ%03d#` with `true.az` rounded to a whole degree (the spec's form). The mount answers `1`. Any other answer or an error:
   log once, send nothing more, and still do the sync (a failed `:SZ` must not break the sync that worked before).
5. Then the existing `:Sr`, `:Sd`, `:CM#`.

The journal gets one line when `:SZ` is sent: the size of the correction in whole degrees (never a coordinate). `scope_sync` answers as before.
A threshold of 2 degrees makes the ordinary star-goto syncs (a fraction of a degree) never send `:SZ`; only a whole-sky recovery does.

## Tests (guider, fake mount with an azimuth zero that is wrong)

- A sync at a pose whose true azimuth is 160 degrees from the mount's sends `:SZ` with the true value, before `:CM#`; the fake mount then reports it.
- Under 2 degrees off: no `:SZ`. Near the zenith: no `:SZ`. EQ mode, no site, bad clock: no `:SZ`.
- `:SZ` refused or the line failing: the sync still goes through, one journal line, no retry.
- Wrapping: mount at 359, truth at 1 is 2 degrees, not 358.
- `horizontal`: a star on the meridian is due south (alt-az) at the right altitude; known azimuths on a made-up site; agrees with `altitude`.

## Review focus

- A wrong solve now moves the azimuth, not only RA/Dec. The front only syncs on a believed solve; the sync is as trusted as before, and the next
  goto or a re-solve is the check.
- The unit's clock has been wrong before (hours); the existing guard on it applies, and a wrong clock would give a wrong azimuth.
- Documentation to change with the code: `daemons/guider/README.md` (`scope_sync`, the `:SZ` note), `docs/validation/guider-reference.md`,
  `docs/research/deferred.md` (close the row), `docs/validation/night-2026-12-21.md` (what is still to prove on the unit).

## On the unit

After the release: a reboot, then a star goto that needs the whole-sky recovery, then a tracking-trail test (round stars with tracking on) and the
Moon button, with no hand-sent `:SZ`.
