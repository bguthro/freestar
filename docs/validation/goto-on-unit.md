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

## First run from the app (release 519)

- The app sent M31 as RA 0.737 h, Dec 41.42: coordinates of date (J2000 is 0.712 h, 41.27), as the front reads them.
- Indoors the goto slewed and failed to solve, then the app could not leave the screen: it sends `iscope_stop_view {"stage":"AutoGoto"}`
  and waits for stock's stop events, and with the job already over we sent the reply alone. The reply now carries the `AutoGoto` cancel
  events (host-tested; the app check of the fix is pending).
- On 521 the app still could not leave: it got the cancel events and kept sending the stage stop (seen with the session recorder). It
  holds itself in the goto until stock's `ContinuousExposure` `working`; 523 sends it whenever a goto ends with the view up, and no
  longer counts the stage stop as a stop of the view. On 523 the owner ran the goto from the app and could leave it.

## The guider's own Sun refusal, release 0.3.1-548 (2026-12-17)

A raw `scope_goto` sent straight to the guider on 4400, aimed at the Sun's position at that moment: answered `207 "too close to the sun"`;
`scope_is_moving` stayed `none` and the arm stayed parked. Before this release only the front refused; a client of the guider (or the
bridge) could slew toward the Sun.
