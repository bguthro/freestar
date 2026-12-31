# The album's Mark button, on a unit (2026-12-31)

Build 0.4.0-48-g8657ea9, indoors, hand-over on. `get_annotate_result` asked of stock (loopback 4700) and of `freestar-stackd` (its control socket)
for the same saved stacks.

| Picture | Stock | Freestar |
|---|---|---|
| a stack stock wrote (M42) | 5 deep-sky objects, and stars | the same 5, the same names and radii, centers within 1 pixel; no stars |
| a stack Freestar wrote before the SIP terms (M81, M13) | 220 `fail to read file` | M81 and M82; M13, NGC 6207 and IC 4617 |

Freestar answered in 0.3 s or less. Before this build, stock was also shown to label a copy of the M81 stack once zero SIP terms were added,
placing M81 and M82 as ours does. The owner then tapped Mark in the app's album and saw it work.
