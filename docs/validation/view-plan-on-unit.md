# View plans on the unit (release 0.3.1-542, 2026-12-17)

Design `superpowers/specs/2026-12-16-view-plan-design.md`, plan `superpowers/plans/2026-12-16-view-plan.md`. Hand-over on, a test client
through the front on 4705 (`tools/validation/app_session.py`), indoors, arm parked before and after. Targets M 31 and M 45 (public
coordinates, far from the Sun). Windows opened about 1 and 4 minutes after the start; no solver tile exists for them, so every goto
ends on the target and the solve fails 251 (as in `goto-on-unit.md`). The stack stage is therefore not yet reached on the unit.

| Step | Result |
|---|---|
| `set_view_plan`, two items | code 0 at once; `ViewPlan working`, then `Target working` when the first window opened |
| First item | goto (slew about 26 s), `ScopeGoto complete`, `PlateSolve fail 251`, `AutoGoto fail 251`, `Target fail 251`; the plan went on |
| Second item | waited for its window (about 150 s), the same sequence, `Target fail 251`, then `ViewPlan complete` (no park: `viewplan_gohome` false) |
| `set_view_plan` with a window an hour away, then `stop_func {"name":"ViewPlan"}` | code 0; `ViewPlan cancel` 4 s later; nothing moved |
| A second `set_view_plan` over a waiting one | code 0 at once; the old plan sent `ViewPlan cancel`, then the new one `ViewPlan working` |
| `clear_view_plan` | code 0; `ViewPlan cancel` |
| `stop_func {"name":"Exposure"}` | not ours: went to stock, code 0 |

Found while testing: the front closes a client that sends no bytes for 15 seconds (corrected 2026-12-20; this said about two minutes), so a client that waits for a window needs
the app's `test_connection` heartbeat (the first run lost its connection that way; the plan itself was unaffected).
Not yet seen on the unit: the stack stage, the daylight refusal, the park at the end, the LP filter change per item, the wheel and
dark steps inside a plan. Host tests cover each; the night run covers them on the sky.

## The focus before an item's stack, indoors (2026-12-20, release 665)

`plan_target_af` ends the live view and then runs one star auto-focus. A plan does not run in daylight, so those two steps were run by hand
on the daemon sockets: star view for 5 s, `iscope_stop_view`, `start_auto_focuse`. The sweep took the camera and ran all its positions
(18.9 s), ended `fail` 279 `no star is detected` at position 1403 (the first position, as expected with the arm closed), and put the
focuser back to where it was (1563). No camera error. Still unseen: a plan doing this itself, on stars.

## A plan cut off by a front restart (2027-01-01, on the sky, release 0.5.0-93)

A 4 minute, one target plan from a test client (`set_view_plan`). The front was restarted with 3 frames stacked. The stack daemon carried on,
ended by itself at the deadline the front had given it (the window's end plus a minute; state `cancel`) and saved its picture. The plan itself
does not resume, and the arm stays open (as designed). 10 of the 24 frames were dropped in the last 90 s, reason not logged then.
