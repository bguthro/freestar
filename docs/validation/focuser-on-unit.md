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

## Release 0.3.1-354 (2026-12-13): `start_auto_focuse` and `freestar-focus` in the image

Installed over 0.3.1-346 and confirmed (pending no, tries 0). OBSERVED: `/usr/lib/freestar/freestar-focus` is in the image (`--help` prints its usage), and the stock world
started normally. `start_auto_focuse` / `stop_auto_focuse` are in `freestar-stackd` (host-tested with a fake focuser and camera; NOT run on the unit: a run sweeps the focuser
by up to 160 steps each way, so it waits for the owner, and indoors it would only find no stars).

OBSERVED once, during that reboot: a read of `/home/pi/.ZWO/eaf.xml` a few seconds after the boot showed `position` 2600; the file was rewritten at 18:29:46 (about 40 s into the boot) and
read 1563 from then on, and stock's `get_focuser_position` answered 1563. So stock rewrites its position file while it starts, passing through 2600 (a homing move at the end of the
travel, mechanism not established). Consequence: read the position only once stock has finished starting, or has been stopped for a while. `EafFocuser` reads the file at the start of
every move, which is after the stock world has been stopped in every procedure here.
