# Do not disturb under the hand-over: the lamps go out while observing

## Why

The app's "do not disturb" (`dark_mode`) makes stock switch off the power lamp and the battery lamps while a view runs. Under the hand-over the
views are Freestar's, so stock never does, and the lamps stay lit at night. Observed on the unit 2026-12-23 (stock alone, Scenery view): GPIO
85 and 86 (power lamp) and 110, 111, 116, 117 (battery lamps, `pwm_gpio` channels 1 to 4) go low at the view start and high at the stop.

## Behavior

- While the hand-over is on, `dark_mode` is true and a view is running (live view, stack, goto, or the gap between them), the lamps are off.
- Otherwise they are as they were before. Turning `dark_mode` off mid view, stopping the view or ending the hand-over all restore them.
- Stock still runs and may write the lamps, so the off state is written again every 2 s.
- The state to restore is kept in a file, so a front that restarts restores it.
- Not in scope: sound (our daemons make none), lamp brightness, the other GPIO lines.

## Approaches

- **In the front (chosen by the owner).** One thread, which asks the daemons whether a view runs and stock for `dark_mode`. One place for every view.
- In each view daemon: two copies, and a change of view could light the lamps in between.
- A separate watcher in `freestar-system`: lags, and knows less than the front about gotos and restarts.

## Interfaces

`/dev/pwrled-misc` (read: the mode; write: the mode, no newline) and `/dev/pwm-gpio-misc` (`GET_MODE`, `GET_LEVEL`, `SET_LEVEL`; a channel not in
mode 1 is left alone). Both are `docs/specs/drivers/`.
