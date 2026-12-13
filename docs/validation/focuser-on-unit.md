# The focuser driver on the unit (2026-12-13, release 0.3.1-346)

Code: `daemons/imaging/src/focuser.rs` (`EafFocuser`, `EafXml`, `EafDevice`), command `daemons/imaging/src/bin/focus.rs` (`freestar-focus status | move N`).
Spec: `docs/specs/drivers/eaf.md`. The owner approved the move; the unit was indoors, parked, stock world stopped, wheel open.

## What was done

`freestar-focus` was cross-built (not part of the release image yet) and copied to the unit. With the stock world stopped:

| step | result |
|---|---|
| `status` | `{"position": 1563}` (stock's `~/.ZWO/eaf.xml` said 1563, direction 1) |
| `move 1663` | ok, 1.16 s (100 pulses at 1.5 ms is 0.15 s, plus the 0.85 s power-down hold); position file 1663, direction 0 |
| `move 1563` | ok; position file 1563, direction 1 (as before) |

After starting the stock world again, stock's own `get_focuser_position` answered 1563. So the file is shared correctly, the pulse count completed, and the stepper was powered
down each time (the move ended and the command returned).

## What was NOT seen

- That the lens actually moved: the camera saw only black (mean 463 and 459 against a black level of 464, at 20 ms gain 20 and 500 ms gain 28), so no frame showed a change, and
  there is no encoder. The evidence is the counted pulses, the timing and the file, not the optics. The sound of the motor was not heard (nobody was there).
- A sweep on stars, `start_auto_focuse` in `freestar-stackd` and the `AutoFocus` events: the next clear night.
- `freestar-focus` is not in the release image yet.
