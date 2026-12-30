# freestar-optics: freestar-opticsd

The only mover of the filter wheel and the focuser while the camera hand-over is on (design:
`docs/superpowers/specs/2026-12-29-optics-design.md`). The stock world has no focuser node then; `handover.sh` starts and stops the daemon.
**Status: built and tested on the host; not yet run on a unit.**

- **Socket** `/run/freestar/optics.sock` (mode 0660, group `pi`): one JSON request and reply per connection, as the view daemon's. The front
  sends it the app's wheel and focuser methods (`daemons/front/stack-routes.json`), and `poll_events` drains `WheelMove` and `FocuserMove`.
- **Focuser** (`src/focuser.rs`, `docs/specs/drivers/eaf.md`): 0 to 2600, stock's position file `~/.ZWO/eaf.xml` (position, direction,
  backlash). A move is clamped to the travel, reports its target as the position while it runs, and can be stopped. `move_focuser` with
  `"quiet": true` (our scenery autofocus) sends no events.
- **Wheel** (`src/wheel.rs`, `docs/specs/drivers/pwm_gpio.md`): 0 dark, 1 IR-cut, 2 light-pollution; open loop. Only channels 8, 9 and 12
  are touched. It goes to 1 at start. `get_wheel_position` answers -1 while it moves or when it is not known.
- **Settings** `/home/pi/freestar/optics.json`: the focuser and wheel settings the app reads and writes (stock's values as defaults) and
  `homing`.
- **Homing is off** until the owner has heard it once. With `"homing": true`, the first start after a boot (mark `/tmp/zwo/eaf_inited`,
  stock's) drives the whole travel toward zero twice and returns to stock's stored focus position. It cannot be stopped.
- **Not offered:** setting backlash or re-zeroing from the app (`set_focuser_value` answers 210); `get_focuser_caps` is refused by the front.
- **Known limit:** stock still has `pwm-gpio` (LEDs, heater), and may move the wheel itself when a setting changes; the position reported here
  is then wrong until the next move.
- **Clients** in `src/client.rs`: `freestar-stackd` and `freestar-viewd`'s autofocus.
- **Rollback:** switching the hand-over off stops it, and stock opens the focuser again from `eaf.xml`.
