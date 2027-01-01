# The album's Mark button, on a unit (2026-12-31)

Build 0.4.0-48-g8657ea9, indoors, hand-over on. `get_annotate_result` asked of stock (loopback 4700) and of `freestar-stackd` (its control socket)
for the same saved stacks.

| Picture | Stock | Freestar |
|---|---|---|
| a stack stock wrote (M42) | 5 deep-sky objects, and stars | the same 5, the same names and radii, centers within 1 pixel; no stars |
| a stack Freestar wrote before the SIP terms (M81, M13) | 220 `fail to read file` | M81 and M82; M13, NGC 6207 and IC 4617 |

Freestar answered in 0.3 s or less. Before this build, stock was also shown to label a copy of the M81 stack once zero SIP terms were added,
placing M81 and M82 as ours does. The owner then tapped Mark in the app's album and saw it work.

## The live stacking screen's button

Recorded indoors on build 0.4.0-51 with a dummy stack (`register: identity`, arm closed): the app's Mark sends `get_annotate_result {"img_id": 65535}`
three times for three taps and nothing else. The answer from a solved stack (build 0.4.0-53-g2a87bdd) was host-tested only at the time; the owner counts it done (2026-12-31). The dummy stack's dither
moved the mount a step off its park position; a park restored it.

## Bright stars (build 0.4.0-51-gff6ef0b)

On stock's M42 stack the same stars are placed within 1 pixel of stock's. Differences in naming only: stock calls 42 Ori also `c Ori`, names
θ² Ori "Mizan Batil II", and lists the Trapezium's A, C and D separately where ours lists θ1 Ori once. Stock's replies for these pictures held no
constellation entry. M81 and M13 hold no named star to magnitude 7.

