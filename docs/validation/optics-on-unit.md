# The filter wheel and focuser under `freestar-optics`: seen on the unit

## Stock without the focuser (2026-12-29, release 0.4.0-2, indoors, hand-over on)

The design's first question (`superpowers/specs/2026-12-29-optics-design.md`): a changed `stock-world.sh` that also leaves `/dev/eaf-misc`
out of the stock world was run through a runtime unit override (gone at a reboot, and removed afterwards).

- The stock world started; `test_connection` answered and the imager was still up after a minute.
- `get_focuser_position` answered 318 `device not connected`; `get_device_state`'s `focuser` was `{"state": "close"}`.
- The wheel read 1. The camera, stack, view and front daemons stayed active.
- Restored: the focuser read 1563 again, stock's own answer and `eaf.xml`.

## `freestar-opticsd` installed (2026-12-29, build 0.4.0-20-gf4bada1, indoors, hand-over on)

- The four camera daemons were active; the daemon's journal showed no error. Homing was off.
- Focuser: 1563 at start; moved to 1663 and back over the daemon's socket. The position and `eaf.xml` (position and direction) followed
  each move, the file kept its mode and group, and no move marker was left. `eaf.xml` was already root-owned, mode 0666, before the move.
  **Not shown:** that the motor turned (open loop; nobody listening, no focused scene).
- Wheel: positions 1, 2, 0, 1 were accepted and reported back. A 1 s frame at each read the black level (about 485; the first, 520, was
  not repeated at the same position), so the camera saw no light. **Not shown:** that the wheel moved.
- **Not tried:** the app's wheel, focus and light-pollution controls, a dark run, an autofocus, homing, hand-over off and on again.
- After the install the scope was off the network for about 20 minutes: the journal shows the access point dropping it twice in the first
  minute of the boot (the second time reason 15, the key handshake timing out), before the daemon had started. Later SSH stalled before its
  greeting while HTTP and discovery answered, after a large journal search over SSH; the cause was not found. A power cycle cleared it.

## The app's controls (2026-12-29, same build, arm open)

- The LP filter switched from the app made a sound from the scope (the owner): the wheel moves. Afterwards the daemon read position 1, LP off.
- Manual focus from the app reached the daemon: the position and `eaf.xml` went from 1563 to 1543. No sound was heard; moves that small
  pulse the motor for some tens of milliseconds. **Still not shown:** that the focuser motor turns.
- A later manual focus move from the app made the motor click (the owner): the focuser turns. It ended at 1563, mid-travel.

## First homing (2026-12-29, same build, the owner listening)

`homing` was switched on, stock's mark removed and the daemon restarted. It finished without an error, wrote the mark and left the focuser at
1563 (stock's `focal_pos`). The owner heard the same sound as at a reboot. Homing is now on by default; on this unit also set in `optics.json`.

2026-12-30, build 0.4.0-32-g5bde87d: the first homing from a real reboot. The mark was written as the unit came up, no cut-move marker was left, and the focuser read 1563.

## A star autofocus on the sky (2026-12-30, build 0.4.0-32-g5bde87d, hand-over on)

`start_auto_focuse` through the front, on M34 after a goto, the daemon moving the focuser: a sweep of 1403 to 1803, settled at 1599 in 28 s,
`AutoFocus` `complete`. The same night the app's polar alignment and a mosaic ran with the daemon in place.

## The wheel needs the sensor's power (2026-12-30, build 0.4.0-34-g92f1c21, hand-over on, stars in view)

A dark run failed `light_in_dark` twice. 2 s exposures showed the same stars with the wheel "closed", "open" and on the filter: the wheel
had not turned, while every move answered success (there is no position sensor). The daemon's pulses were on the lines as intended.

| Wheel command | Camera | Seen in the next frame |
|---|---|---|
| any, from the daemon or from stock | idle | no change |
| open, then close, from the daemon | live view streaming | stars, then dark |
| open, from the daemon | idle, the sensor held on through `power/control` | stars |

So the earlier entries above that answer a wheel command with no view running do not show that the wheel turned. The focuser does not
depend on it: with the camera idle a move to 1900 turned the stars into discs and the move back made them sharp.

**Fixed, build 0.4.0-37-gc99c698, same night.** With the camera idle and stars in view, `set_wheel_position [0]` gave a dark frame and
`[1]` brought the stars back. `start_create_dark` with the wheel closed then ran to `DarkLibrary complete`.

In a view plan the same night the item with the LP filter moved the wheel to it and back: the sky in its 10 s frames stood 16 to 32 counts above the
dark level, against 160 to 272 in the IR-cut items before and after (other fields, so only the size of the drop is meant).

## A restart with the wheel closed (2027-01-01, indoors, build 0.5.0-57)

The wheel was sent to 0 and `freestar-opticsd` restarted: it reported 0 afterwards. Sent to 1 and restarted: 1. The unit's `ExecStopPost`
(`--release`) logged no error. That the motor lines are dropped after a daemon dying in a drive was not provoked.
