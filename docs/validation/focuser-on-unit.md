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

## Where the factory default focus comes from (2026-12-13)

Read from the stock imager (v3.5.0 decompile, names and constants only) and from the unit's config, read-only.

- The imager keeps two focus numbers, `g_focal_pos` (current) and `g_factory_focal_pos` (default). They are stored in
  `/home/pi/.ZWO/ASIAIR_imager.xml` under `setting2/imager/focuser/` as `focal_pos` and `factory_focal_pos`
  (`_wide` variants for a wide camera, which the S50 does not have).
- `LoadHotSetting` reads `focal_pos` at startup. If the key is absent it uses a built-in default: 0x65c (1628) on an S50
  and 0x4f8 (1272) on an S30 or S30P. For a wide camera the default is read from an I2C EEPROM instead
  (bus 5, address 0x50, register 0x13C7). Not applicable to the S50.
- `factory_focal_pos` is read the same way. If the key is missing, the model default above is used.
  A value of zero or less is refused.
- `reset_factory_focal_pos` (`Reset2FactoryFocalPos`) writes `factory_focal_pos` into `focal_pos`. Freestar refuses it (see system-classification).
- Auto-focus uses it as its starting guide: `getDefaultFocusStep` returns the factory value, or the autofocus object's own field if it is zero.
- On this unit: `focal_pos` and `factory_focal_pos` are both 1563. The factory entry carries the stamp 20240315_130303, so it was
  written at the factory or during calibration, not by the built-in default (1628). `eaf.xml` (the motor position) also reads 1563.
- Not established: whether stock writes `focal_pos` back after each auto-focus (the file changed 2026-12-12, which fits). The
  reason stock moves the motor to 2600 at boot is still unknown.
- For Freestar: `start_auto_focuse` now centers its sweep on `factory_focal_pos` from this file (host-tested; not run on the unit). If the key is missing, unreadable or outside 0-2600, it centers on where the focuser is. The focus still returns to where it started on cancel or failure.

## First `start_auto_focuse` on the unit (2026-12-13, release 0.3.1-358, indoors, wheel closed, owner-approved)

Run through `systemctl start freestar-stackd` (which stops stock), a script on the unit sending `start_auto_focuse` to the stack socket,
and polling `eaf.xml` every 2 s; then the Freestar units were stopped and `freestar-stock-world` started again, the wheel reopened.

OBSERVED:

- With stock stopped for about 4 s, `eaf.xml` read 1563 (the factory value too).
- `start_auto_focuse` answered code 0 with an `AutoFocus` `working` event at once.
- The first sweep position was **1403** (1563 - 160, centered on `factory_focal_pos`), reached about 1.5 s after the call (position file read 1403).
- No stars indoors: the first sample failed and the event was `fail` with `error: no_stars`, `position: 1403`, 2.8 s after the call.
- The focuser was put back: the file read **1563** two seconds later and again after the Freestar units stopped and stock restarted.
- Stock came back (`test_connection` answered), the wheel read 1 (open). No image files were written and nothing was left in `/tmp`.

NOT seen: the lens physically moving (the camera sees nothing indoors); a full 9-position sweep and a fit (needs stars); the cancel path on
the unit (host-tested only). The sweep stops at the first sample with no stars, so the later positions (up to 1723) were not visited.

## The star autofocus under the hand-over (release 0.3.1-568, 2026-12-17)

`freestar-stackd` now moves the focuser through the stock imager's `move_focuser` while stock answers (stock runs beside it under the
hand-over, and the scenery focus does the same), waits by the clock after each move (0.8 s plus 1.5 ms a step), reaches every position from
above (an upward move goes 80 steps past and comes back) and sends stock's graph after every sample (`AutoFocus` `working` with `result`:
`x_scale`, `y_scale`, `points`, `status_flag`). Host-tested; the sweep's moves and the graph events have tests of their own.

Indoors, arm parked, wheel open, `start_auto_focuse` through the front on 4705: code 0, then `AutoFocus` `working`, `start`, and after about
7 s `fail` code 279 "no star is detected" at position 1403. Focuser positions read every 0.3 s: 1548, 1509, 1469, 1430, 1403 (down to the first
position, from above), then 1406 to 1643 (back up past the origin) and 1619, 1578, 1563 (down onto it), and it stayed at 1563, where it began.
Not seen: a sweep on stars, so the graph points, the best position and the app drawing the curve wait for a clear night.
