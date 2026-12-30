# Filter wheel and focuser under the hand-over (`freestar-optics`): design

Status: draft, for the owner's approval. Stage 5 (`research/imager-roadmap.md`: "focus and filter wheel").

## Intent

Freestar replaces the stock imager piece by piece. Under the hand-over the stock imager still drives the filter wheel and the focuser: the app's
methods are relayed to it, and our autofocus, stack setup and calibration runs ask it to move them. This puts both under one daemon of ours, so
that nothing of ours depends on stock to move either.

## Goals

- The app's wheel and focuser controls work as they do on stock, answered by Freestar.
- Every move of ours (autofocus, the front's wheel steps before a dark or a stack) goes through the same code.
- Switching the hand-over off leaves stock with a true focuser position.

## Non-goals

- Changing anything with the hand-over off.
- The S30 and S30 Pro (other channels and another focuser type); wide cameras.
- A focuser temperature compensation, or anything stock does not do.

## Anti-goals

- Two programs able to move the focuser at the same time.
- A move that can push the focuser past 0 or 2600, other than the deliberate homing below.

## Constraints

- Clean room: written from `docs/specs/drivers/eaf.md` and `pwm_gpio.md`, not from decompiled code.
- `reset_factory_focal_pos` is never sent; `get_focuser_caps` stays refused (it aborts stock).
- Indoor tests keep the focuser near the factory value (1563 on the unit) except where homing is being tested, with the owner present.

## Approaches

| approach | trade |
|---|---|
| **A new daemon, `freestar-optics` (chosen)** | one owner of both, clients ask it; one more service |
| inside `freestar-camerad` | no new service; motor control in the frame server, and its crash takes focus with it |
| a library each daemon calls | no service; two processes could move the focuser at once |

## Design

### The daemon

`daemons/optics`, running only with the hand-over (in `handover.sh`'s `DAEMONS`, started before `stackd` and `viewd`). One control socket,
`/run/freestar/optics.sock`, one JSON request and reply per connection, with `poll_events`, as `stack.sock` and `view.sock` do. One move at a
time for each of the two; a move asked while one runs is refused as stock refuses it.

`daemons/imaging/src/focuser.rs` (the `eaf` focuser, host-tested and seen moving the unit) moves into this crate. It gains what it lacks: stop
during a move, the current position while moving, and stock's backlash (from `eaf.xml`, none on the S50 unit). The wheel is new: the pulse and
move tables of `pwm_gpio.md`.

### Focuser position

It stays in stock's `eaf.xml`, written after every move, so either system reads the other's.

**Homing** (`eaf.md`, "Homing"). Once a boot, stock drives 2600 steps toward zero twice at its fastest speed, then goes to its stored focus
position (`focal_pos`: the last autofocus result, or what a setting said). A stepper has no sensor, so this re-establishes zero against the
end stop. Under the hand-over stock no longer can, so the daemon does the same at its first start after a boot (the same mark). It shipped
switched off until the owner had heard it once; heard 2026-12-29 (the same sound as a reboot), and on since. Because the daemon returns to `focal_pos`, our autofocus records its result there, through stock's
`set_setting` (stock keeps that file in memory, so writing it behind its back would be lost).

### Wheel

Open loop, three positions. At start the daemon moves it to 1, as stock does. Slot names and exposures (`get_wheel_setting`) are kept in a file
of the daemon's own, with stock's values as the defaults.

### Keeping stock out

- **Focuser:** with the hand-over flag set the stock world gets no `/dev/eaf-misc`, as it gets no camera nodes. Whether the stock imager starts
  and keeps answering without it is **not known** and is the first thing tried.
- **Wheel:** `pwm-gpio` also runs the LEDs, the heater and the mount's enable line, so stock keeps it. The app's wheel methods no longer reach
  stock. Stock's own moves are in its camera work, which it cannot do, and in its goto and settings code; the goto is ours under the hand-over. A
  settings change that moved the wheel behind our back would show as a wrong `get_wheel_position`: a known limit.

### Methods

The front routes them to the daemon (`stack-routes.json` gains a backend `optics`). Shapes and error codes are the pinned event spec's
(`daemons/events/spec/catalog/control`).

| | methods |
|---|---|
| focuser | `move_focuser`, `stop_focuser`, `get_focuser_position`, `get_focuser_state`, `get_focuser_value`, `set_focuser_value`, `get_focuser_setting`, `set_focuser_setting`, `open_focuser`, `close_focuser`, `get_connected_focuser` |
| wheel | `set_wheel_position`, `get_wheel_position`, `get_wheel_state`, `get_wheel_setting`, `set_wheel_setting`, `get_wheel_slot_name`, `set_wheel_slot_name`, `set_wheel_unidirection`, `open_wheel`, `close_wheel`, `get_connected_wheels` |

Events: `WheelMove` (`start`, `complete`, `fail`) and `FocuserMove` (`working`, `complete`), built in `daemons/events`; `registry.json` changes
their owner from stock. `get_device_state`'s `focuser` member, which stock can no longer fill, is filled by the front from the daemon. A method or
field the app turns out not to send is answered the simplest correct way, not modeled.

### Our own callers

`stackd`'s focuser (`StockFocuser`, and its fallback on the node), `viewd`'s scenery autofocus and the front's wheel steps (`initialize.rs`, the
plan's and mosaic's) ask `freestar-optics` instead of stock. The `freestar-focus` command does too, or is removed.

## Failure behavior

- The daemon not answering: the app's wheel and focus methods get an error; a stack or dark that needs the wheel fails with a reason, rather than
  taking light frames as darks.
- A move interrupted (crash, power): the position file holds what was last saved; the next boot's homing corrects it.
- The hand-over off: the daemon stops, the stock world restarts with the node and reads `eaf.xml`.

## Testing

Host: the focuser and wheel against fake channels (every move's lines, order, times and limits), the daemon over its socket, the front's routing.
Unit, indoors, in this order:

1. Stock starts and answers with `/dev/eaf-misc` hidden.
2. Each wheel position, checked with the camera: dark (0) against light (1 and 2); 1 against 2 by the color of room light.
3. Focuser moves around 1563, then homing, with the owner present.
4. An autofocus and a dark run through the new path; the hand-over off and on, the position agreeing both ways.
5. The app: its wheel and focus controls.

## Left to the builder

Socket method names inside the daemon, how events queue, the file for wheel settings, service hardening.

## Open

- Whether stock's `set_setting` takes the focus position as the app sends it: checked when the autofocus step is built.
- Which of the methods above the app sends: an app session with the recorder would settle it, and is not needed to start.
