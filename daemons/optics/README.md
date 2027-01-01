# freestar-optics: freestar-opticsd

The only mover of the filter wheel and the focuser while the camera hand-over is on (design:
`docs/superpowers/specs/2026-12-29-optics-design.md`). The stock world has no focuser node then; `handover.sh` starts and stops the daemon.
**Status: built and tested on the host; on a unit the app's filter and focus controls homing at boot and a star autofocus on the sky have been seen; the wheel turning with the camera idle (the daemon powers the sensor for each move) and a dark run have been seen (`docs/validation/optics-on-unit.md`).**

- **Socket** `/run/freestar/optics.sock` (mode 0660, group `pi`): one JSON request and reply per connection, as the view daemon's. The front
  sends it the app's wheel and focuser methods (`daemons/front/stack-routes.json`), and `poll_events` drains `WheelMove` and `FocuserMove`.
- **Focuser** (`src/focuser.rs`, `docs/specs/drivers/eaf.md`): 0 to 2600, stock's position file `~/.ZWO/eaf.xml` (position, direction,
  backlash). A move is clamped to the travel, reports its target as the position while it runs, and can be stopped. `move_focuser` with
  `"quiet": true` (our scenery autofocus) sends no events.
- **Wheel** (`src/wheel.rs`, `docs/specs/drivers/pwm_gpio.md`): 0 dark, 1 IR-cut, 2 light-pollution; open loop. Only channels 8, 9 and 12
  are touched. It goes to 1 at start, unless it was last sent to dark since the boot (mark `/run/freestar/wheel-closed`), so a restart during darks
  keeps it closed. `--release` (the unit's `ExecStopPost`) drops the motor lines after a daemon that died in a move. **The motor is dead unless the image sensor has power**, so each move holds the sensor on through runtime PM (`/sys/bus/i2c/drivers/imx462/*/power/control`) and releases it after; with no sensor to power, the move fails. `get_wheel_position` answers -1 while it moves or when it is not known.
- **Light-pollution filter** (the app's `stack_lenhance`): the daemon keeps it, from `set_setting` and from the app's wheel control. Stock
  is not told under the hand-over (it would move the wheel itself); the front puts the daemon's value into stock's replies, and the stack
  daemon reads it here. While the wheel is closed for darks, a change is kept for when it opens.
- **A daemon that dies during a focuser move:** the move is noted under `/run/freestar/focuser-moving`; the next start stops the pulse train
  and saves the steps taken. After a power cut the saved position is the one before the move.
- **Settings** `/home/pi/freestar/optics.json`: the focuser and wheel settings the app reads and writes (stock's values as defaults) and
  `homing`.
- **Homing** is on, as stock does it (`"homing": false` switches it off): the first start after a boot (mark `/tmp/zwo/eaf_inited`,
  stock's) drives the whole travel toward zero twice and returns to stock's stored focus position. It cannot be stopped.
- **Not offered:** setting backlash or re-zeroing from the app (`set_focuser_value` answers 210); `get_focuser_caps` is refused by the front.
- **Known limits:** stock still has `pwm-gpio` (LEDs, heater). A `set_setting` that names `stack_lenhance` along with other settings still
  goes to stock, which then moves the wheel itself (the app sends it alone).
- **Clients** in `src/client.rs`: `freestar-stackd` and `freestar-viewd`'s autofocus.
- **Rollback:** switching the hand-over off stops it, and stock opens the focuser again from `eaf.xml`.
