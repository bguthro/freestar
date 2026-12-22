# Night session plan, 2026-12-22 (autonomous run, to about 05:00)

The owner approved this and left the night to the session (2026-12-22). It names no site: positions come from the unit, never from here.
The stop rules of [`2026-12-18-night-session.md`](2026-12-18-night-session.md) apply too.

The Moon is about 98% lit, in Gemini, and up most of the night. So: Moon work, bright clusters and stars far from it, the LP filter as needed; no faint-galaxy picture judgments.

## Approved for tonight
- Slews to any sky target (never toward or near the Sun), park, reboot and shutdown; release installs as needed, each from a clean tree.
- Deleting test folders I create. Disk is the limit: 623 MB free is about 25 minutes of 10 s sub-frames, so I copy what matters to the host, then delete.
- One 60 s strace window on the stock imager (D36, D59), and switching the hand-over off and on.

## Before dark
Scope outside and level, battery pack on, compass calibrated if you can; keep the Mac awake and on power.

## Schedule
1. 17:30 Preflight: battery, space, clock, dew heater, focus, a dark at tonight's temperature.
2. 18:15 Today's changes on the sky: a 10 s solved stack on a cluster; frame time, preview, stop and save timings; gradient removal on; 1 to 2 s solved frames.
3. 19:15 Guider: gotos, azimuth at sync (D03), stop mid-slew, park; :CE# on charger against our :CD# (D72).
4. 20:00 Autofocus on stars, ours against stock (D57, D60); plate solver seeded and blind, 2 s frames, a dense field (D15).
5. 20:45 Moon: the Moon button path and its aim (D02, D04), Moon mode exposure and view (D59); the strace window for stock's Moon and star sessions (D36).
6. 22:00 Plans: two items with autofocus, stop mid-item, kill camerad once (D65); the wheel afterwards (D68).
7. 23:00 Fix window: what the first five hours broke, test-first, one release, retest.
8. 00:00 Dither on the sky (D38); continuous capture on stock and ours, its end (D53, D78).
9. 01:00 Mosaic on a cluster: tile leveling, seams, corners (D76, D75, D74).
10. 02:00 No-tile sky, the trailing check (D77); quality gate thresholds, from drops, haze or a nudged mount (D06).
11. 03:00 Long hand-over run with stars, 60 to 90 minutes (D10, D37), and a second fix window on the host while it integrates.
12. 04:30 Last retests, then park and shut down by 05:00; write up.

## While frames integrate (host work, no scope)
Guider limit alerts (D71), busy answers (D73), design notes for photometry (D08) and polar alignment (D09).

## Deferred to another night (your call, 2026-12-22)
Everything needing your phone app (D63, D66, D69) and EQ mode (D70). The session runs without you.

## Stop rules
Battery under 20%, any unexpected motion or mount error: park and stop. Clouds (under 15 stars in a 2 s frame): wait, retry every 10 minutes, do host work.
Site stays out of the repo and logs. Results go to a night validation note, unit-status and the deferred list as each block ends.
