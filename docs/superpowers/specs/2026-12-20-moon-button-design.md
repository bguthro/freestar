# The Moon button: slew to the Moon and center its disc

Date 2026-12-20. Approved by the owner in chat the same day.

## Why

The app's Moon button sends `iscope_start_view {"mode":"solar_sys","target_type":"moon"}` with **no coordinates** (seen 2026-12-20, `validation/night-2026-12-20.md`).
Stock works the Moon's place out itself. Ours slews only when coordinates are sent, so the app showed a black screen at whatever pose the mount
was in. Even at a computed position the Moon missed the 0.71 by 1.27 degree field: the mount's pointing is about one degree off the sky when the
compass was not calibrated, and the Moon's parallax is also about one degree.

## Goal and non-goals

Goal: the button leaves the Moon's disc in the frame, with no help. Non-goals: planets (same method later), following the Moon's drift
against the stars (about 0.5 degree an hour; a periodic re-center is a later item), zoom in the Moon view (needs a recording of the app's request).

## Approaches

1. **Compute, slew, center on the disc** (chosen). No plate solve (they fail in moonlight), no image roll, no compass.
2. Sync like a star goto: needs a solve. Rejected.
3. The owner centers by hand. Not parity.

## Design

- `freestar_sun::moon`: the Moon's topocentric RA/Dec of date from the clock and the site (parallax matters: about a degree). Low-precision
  series, good to about 0.2 degree; the disc step does the rest. The site is read from the guider's file when asked, never kept or logged.
- A Moon start without coordinates takes the computed ones (a start with coordinates keeps them). The Sun rule applies as before.
- `viewd` `save_frame` also works in a `solar_sys` view. `stackd` gets `find_disc` (reads the saved frame like `solve_frame`): the bright
  region's centroid, its pixel area and whether it touches an edge; nothing when no region is big enough.
- The front's Moon goto, after the slew: take a short frame (1 ms; the disc is bright, a glow is not), find the disc. Not found: look around
  the position (rings of 0.4 degree steps, two rings at most). Found: two small test moves (RA, then Dec, 0.1 degree each) measure how the image
  shifts, which gives the 2 by 2 map from image to RA/Dec for this mount and this roll (alt-az or EQ, either sign), then move by the offset;
  repeat until the disc center is within 0.05 degree of the frame center, at most 4 passes. The map comes from the test moves, so nothing about
  the mount's mode, roll or sign is assumed.
- Ends: centered, or not found after the search: the goto still completes at the computed position (the view stays, the app can nudge with
  its arrows) and the log says so. A stop or park cancels at any point as for a star goto.
- Centering is on the lit part's centroid (for a crescent it sits off the disc center by a fraction of the radius; fine for framing).

## Left to the builder

Thresholds (area, edge touch), the exact ring pattern, and event wording (the existing `AutoGoto` events are reused).
