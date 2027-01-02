# `freestar-alpaca` on the unit

2026-12-31, indoors, on a wedge, release 0.5.0-11. The maintainer's S50.

## Seen
- The front's `set_setting {"alpaca_enable"}` turns it on and off; `get_setting` and `get_device_state` say so. Off: nothing listens on 11111 or 32227.
- Discovery answers `{"AlpacaPort":11111}`; the management calls and the telescope reads answer.
- Parked: `MoveAxis`, a slew and `PulseGuide` are refused (0x408). A different site or time is refused (0x401).
- `Unpark` opened the arm (to declination 2.5) in about 17 s.
- `PulseGuide`, 2 s at 0.5 x sidereal: north and south +/-15" in declination, east and west +/-15" in the RA coordinate, as read from the mount.
- The guider's `scope_abort_slew` (the app's stop) ended an Alpaca `MoveAxis`; the mount stayed still for the 9 s watched.

## Found
- After tracking had been on and was switched off, an axis move ended by `:Qn#` left the mount reporting a move (status digit 3) with the motor
  stopped, for minutes; `:Te#` was refused (207) and slews, parks and rates with it. `:Q#` cleared it. Either direction, with 1 s or 10 s between
  `:Td#` and the move. `:Q#` after the stop, then `:Te#`, worked. Every `MoveAxis` does this, so the guider now sends `:Q#`.

## With the fix (release 0.5.0-12, same day)
The pulses again, then each through Alpaca:
- A `MoveAxis` whose client went silent stopped by itself; 5 s later it was still, `Slewing` false, tracking back on.
- The switch turned off during a `MoveAxis`: the mount at rest and tracking, both ports closed; on again, nothing moved.
- A synchronous slew 3 degrees in declination arrived within 1" (30" in the RA coordinate, as read).
- `Park` closed the arm, tracking off.

## N.I.N.A. (PINS) connects
2026-12-31, release 0.5.0-12, mount parked. PINS 3.3.0.1069-nightly on a Raspberry Pi 5, same LAN.
- A mount search in Touch-N-Stars listed `Seestar S50` from discovery; connecting succeeded. PINS read parked, not tracking, not slewing,
  and pulse guide, slew and park as available. No motion was commanded.
- Just after PINS started, two API rescans did not list it; the search from Touch-N-Stars later did. Cause not looked into.
- Release 0.5.0-22, same day: PINS also listed and connected the camera (1080 x 1920, 2.9 um, RGGB, gain 80), the focuser (read 1554)
  and the filter wheel (read IR cut). No exposure or move was commanded.
- A 2 s exposure from PINS (not saved) arrived: 1080 x 1920, 16 bit, median 12680, max 44553. It first needed PINS's missing
  `libOpenCvSharpExtern.so` built on the Pi; that was PINS, not this server.

## Camera, focuser, filter wheel and dew heater (stage 2)
2026-12-31, releases 0.5.0-21 and 0.5.0-22, indoors, mount parked, driven over HTTP from another host.
- All five devices are listed. Focuser: moved 30 steps and back. Filter wheel: all three slots and back. Dew heater: 10 then 0, read back.
- Camera: exposures of 1, 5 and 15 s were ready after 2.6, 6.4 and 16.3 s; 1080 x 1920 `ImageBytes`, downloaded in under 1 s. The signal above
  the dark level grew with the exposure. The two green phases of the GRBG pattern read alike. A dark frame read flat and the wheel went back.
  Sensor temperature read.
- Abort: on 0.5.0-21 a start right after an abort was refused as "the app has the camera" (camerad was silent for up to 1.8 s while the
  sensor stopped). On 0.5.0-22 four starts right after an abort were all accepted, in 0.7 to 1.3 s.
- Priority: while an Alpaca exposure ran, the app's `iscope_start_view` was answered 268; while the app viewed, `StartExposure` was refused;
  after the view stopped it worked.

## N.I.N.A. (PINS) on the sky
2026-12-31, releases 0.5.0-22 and 0.5.0-26, on a wedge outdoors, driven through PINS's API.
- Capture and ASTAP solve worked first time. Sync, then slew and center, ended about 1 arcmin from the target.
- Three point polar alignment: on 0.5.0-22 it read several times too high, because tracking stayed off after every `MoveAxis` (the guider
  refuses `scope_set_track_state` for a moment after an axis stops, and that was ignored). Fixed in 0.5.0-26: tracking read on after
  every move. With tracking held on, two of three runs agreed with an independent three-solve fit of the axis to a few arcmin; the third
  differed by about a quarter degree (not explained; declination play may be it). Wedge altitude was adjusted from that fit.
- Red against blue: a red giant read redder than blue. Tracking drift over 5 minutes was a few arcsec a minute.
- Declination has about 10 arcmin of play (`MoveAxis` in 3 arcmin steps, solved after each): after a stretch some steps move nothing, so
  4 s pulses north and south, and a small declination correction after a sync, did not move. Of 4 s pulses, east moved 30 arcsec as
  expected and west 13.
- Autofocus in PINS gave up with steps of 50 and 20: the first, farthest-out frame had no detected star, which fails the run through a PINS
  bug (D112). With step 10 and 10 s exposures it completed: 11 points, a clean V, 3 to 15 stars a frame. Focus set from its result.

## Not yet checked
 a subframe; an app stack or plan against an exposure;
ConformU, Stellarium, the smallest pulse step; dithering, alt-az.

## Keeping off the camera (2027-01-01, indoors, release 0.5.0-65)

- An app `set_wheel_position` through the front during an 8 s Alpaca exposure: 268. The same request after it: 0.
- `StartExposure` right after `hold` on the control socket: 1035 (the app has the camera). 4 s later: taken.
- Not seen: the front sending `hold` between the steps of a real stack start or plan (host-tested).

## ConformU 4.5.3, indoors (2027-01-01, release 0.5.0-79)

Run from its Linux build in a container, each of the five devices with `alpacaprotocol` and `conformance`, the telescope with the filter
wheel closed. No errors anywhere. Focuser, filter wheel and switch passed conformance outright.

Fixed from what it found (host-tested): a wrongly capitalised URL or `PUT` parameter name was accepted; a camera or telescope kept the last
client's picture or target; a frame too big was refused when set rather than when exposed; and the guider read `lunar` tracking back as
`solar` and the reverse (the mount numbers them sidereal, lunar, solar; seen on the unit).

Left, as designed: a site or time that is not the telescope's is refused; a slew within 30 degrees of the Sun is refused.

Left, to look at under the sky: pulse guides read about 0.5 s of right ascension more than asked, the same sign east and west (the reading
drifts between the two, not the pulse); goto and sync tests end 14 to 104 arcseconds from the target, against ConformU's 10.

Run again on release 0.5.0-83 (camera and telescope): the camera passed outright, both protocol checks had no issues, and what is left on
the telescope is the refusals above and the pulse and pointing readings.

## Stellarium 26.4, indoors (2027-01-01, release 0.5.0-83)

Stellarium 26.4 on a Mac, its own Alpaca telescope client, unpark done outside it. The owner's slews reached the scope, it arrived at the
target Stellarium sent (within about an arcminute), and the owner saw the reticle on the object. The client refuses to slew a parked telescope
and has no unpark (its source, read on master): unpark by opening the arm in the Seestar app. Sync and stop were not tried.

## Stellarium 26.4 under the sky: abort and sync (2027-01-01, release 0.5.0-83)

Outside, on a wedge, polar aligned by the app. **Abort slew** stopped a long slew well short of the target. A slew to Capella ended 49
arcminutes off (blind astrometry.net solve of a view frame); after moving onto the star (0.9 arcminutes), a sync from Stellarium left the
mount reading Capella to about an arcminute.

How Stellarium syncs: the slew window's **Sync** sends the coordinate boxes, not the selected object, so press **Current object** first (a
first try sent a point far from the sky the scope was on, and the mount took it). Its sync shortcut did nothing on the Mac.

Goto offsets over Alpaca (no solve correction), same evening, after a sync on another field: Double Cluster 3.2 and 5.0 arcmin, M34 3.8,
Mirfak 8.2, Hamal 10.7, Alpheratz 27.4. The app's own goto solves and corrects, so this is the mount's model alone.

Open: why the first slew was 49 arcminutes off after the app's polar alignment, and why the app's `start_solve` failed three times on a view
with some 66 stars that the blind solve found at once (Capella is outside Freestar's tiles).

## Pulse guiding under the sky (2027-01-01, wedge, release 0.5.0-99)

Four still frames, then runs of four pulses one way, eight back and four forward again, with the shift of 66 to 137 stars measured
between view frames (4.75" a binned pixel). Still frames moved under 1" a step.

| Pulses | Expected at 0.5x sidereal | Seen |
|---|---|---|
| RA 2000 ms, east and west | 15" | about 14" (half the east to west difference), on the first pulse, no dead zone |
| RA 500 ms, east and west | 3.75" | moves both ways; about 4" to 7", RA drift of a few arcsec a step blurs it |
| Declination 2000 ms, south, after four north pulses | 15" | nothing for four pulses, then 10" to 14" a pulse |
| Declination 2000 ms, north, after that | 15" | nothing in four pulses |
| Declination 500 ms | 3.75" | nothing (all inside the play) |

So declination does not move within at least 8 s of pulses (60") after a reversal, which agrees with the play of about 15 arcmin in
D110: a guider using these pulses gets no declination correction after a reversal. 100 ms pulses are below what this method resolves
and were not run. A first attempt the same night was thrown away: the sky had clouded and the "stars" were hot pixels.

## Goto offsets after a sync (wedge, release 0.5.0-104)

A goto to M67, a sync (`synctocoordinates`) to the blind solve of what was there, then gotos with no further correction, each solved.
Two rounds, each starting with a new sync:

| Field (from the synced M67) | Offset, round 1 | Round 2 |
|---|---|---|
| M67 again | 1.0' | 0.4' |
| M44 | 5.2' | 5.5' |
| M81 | 14.4' | 13.8' |
| M3 | 32.9' | no solve |
| M51 | 37.4' | 38.8' |
| M67 at the end | 5.5' | 4.7' |

A sync takes (33' off before it, under 1' after), and corrects the neighborhood only: the offset grows with the distance from the
synced field and repeats from round to round, so it is the mount's geometry or alignment, not noise. The app's goto and the view's goto
solve and correct on arrival, so this is what a plain Alpaca client gets without its own solver.

