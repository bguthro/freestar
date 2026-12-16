# The app's goto under the hand-over, on the unit

2026-12-16, indoors, hand-over on, from a test client on 4705 (not the app). Release 0.3.1-519-g1b3cd00.

| Case | Seen |
|---|---|
| Target at the Sun | 207 "too close to the sun"; the mount did not move |
| Goto to M31 | accepted; slewed to the target; `PlateSolve` fail 251 after about 1 s (no star tile there, indoors); `AutoGoto` fail 251; the mount stayed on the target, the view stayed up |
| `iscope_stop_view {"stage":"AutoGoto"}` mid-slew | the slew stopped; `AutoGoto` cancel (253); backlash clearing, then still |
| `iscope_start_stack` mid-slew | 203; the slew went on |
| `scope_park` mid-slew | the slew was stopped and waited out (about 6 s), then the park ran: `ScopeHome` complete, arm closed |

## What the first run found (release 0.3.1-517)

The same park was accepted and did nothing: the arm stayed raised. After an abort the mount clears backlash for about 10 s and ignores
what it is sent meanwhile; the front waited only 5 s. A park from idle closed it. Fixed in 519 (wait up to 30 s, before a park and
before a slew).

## Not proven here

A goto that solves and centres, and what the app shows (`night-tests.md`). No star tile covers the targets tried.
