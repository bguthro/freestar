# The camera hand-over, on the unit (2026-12-14, release 0.3.1-389-g2f4871a, indoors)

Design: [switch-over design](../superpowers/specs/2026-12-14-switch-over-design.md). Plan Task 9. Driven from the Mac with
`tools/validation/app_session.py` (the front's signed handshake and rpc1, with the owner's own key); the Seestar app was not run.
The wheel was closed for the dark steps and reopened after.

## What was seen

| Check | Result |
|---|---|
| Release installed the normal way | `CONFIRMED 0.3.1-389-g2f4871a` 13:37:04Z, previous 372, `pending: no`. |
| Off is unchanged | stock world active with 28 camera nodes in its /dev, camerad, stackd, viewd inactive, no 4800 redirect, `handover.sh status` off. |
| `handover.sh on` | stock restarted (new imager PID) with 0 camera nodes; camerad, stackd, viewd active; `stack.sock` and `view.sock` are `root:pi` 0660; redirects 4700 to 4705 and 4800 to 4810 present. |
| Stock imager stable camera-less | one PID (3018) from switch-on through every step below, checked at the start and every 30 s for 120 s. |
| `connect`, `status` | handshake ok; `test_connection` and `get_view_state` code 0. |
| `view` | `iscope_start_view`, 5 frames read from 4800 (redirected to viewd), each 1080 x 1920, `stop_streaming`, `iscope_stop_view`: ok. |
| `stack` | `iscope_start_stack` code 0; a `Stack working` event arrived through the front; `get_stack_state` working; `iscope_stop_stack`. |
| `dark` | alone: `start_create_dark` 1 frame of 1 s, `DarkLibrary complete`. Run straight after the stack it got code 207 (the stack was still stopping); the events step then showed the `DarkLibrary` events arriving. |
| `events` | `Stack`, `PiStatus`, `DarkLibrary` x2 seen. |
| Wheel, stock camera-less | `set_wheel_position [0]` then `[1]` through stock: `WheelMove complete`, position read back 0 then 1. Stock does not refuse it. |
| Mount, stock camera-less | `scope_park` through the front: `ScopeHome working` then `complete` in 2 s. Stock does not refuse it. |
| `handover.sh off` | daemons inactive, stock restarted with 36 camera nodes (28 before: the count differs, not looked into), 4800 redirect gone, wheel reads 1, flag removed. |

The two 1 s test masters the dark step made were removed (exact names), and the empty `darklibrary/1s` directory.

## Found

- **The dark's temperature label is 0.0 C under the hand-over.** The IMU read (patch of 2026-12-14) is skipped while a `zwoair_imager`
  runs, and stock runs camera-less now. The master was named `MasterDark_1_1.0s_0.0C_...`. Fix: read the IMU also when stock runs
  camera-less (the EBUSY is from the sensor buffer, which stock holds on; the read switches it off for a moment, as before). Deferred.
- An empty `Conflicts=` in a drop-in does not clear the dependency (systemd 257, `systemctl show -p Conflicts` before and after): the
  hand-over uses start hooks (`handover.sh claim|release`), found by review before the build.

## Not proven

The Seestar app itself (`app-run.md`); stars (auto-focus, a real stack); a reboot with the flag set (the boot service and its confirm
guard have host tests only); the stock imager over hours camera-less; a daemon crashing mid-run with the app connected.

## Follow-up on release 0.3.1-391-g63bd0b7 (same day)

| Check | Result |
|---|---|
| Dark label | fixed: while the stock imager runs, stackd asks it for `get_sensor_temperature` on loopback (`stocktemp.rs`); a 1 s dark was named `MasterDark_1_1.0s_26.3C_...` (was 0.0C). Test master removed. |
| stackd killed (exact PID, `kill -9`) with a client connected | the next camera call got 207, systemd restarted it, the call after 6 s got 0, and the client connection never closed. |
| Reboot with the flag set | back up with the hand-over on: stock camera-less (0 camera nodes), camerad, stackd, viewd active, `freestar-handover` `Result=success`, release `CONFIRMED` by itself; the full session (connect, status, view 5 frames, stack working) passed again. |
| Off again | flag removed, wheel read 1. |

Still not proven: the app itself, stars, hours of stock camera-less. Known and left: the event hub holds its lock while writing to each client, so
one stalled client could delay events to the others for up to the 30 s write limit (deferred.md).

## After the whole-branch review fixes: release 0.3.1-393-g06c0ab5 (same day)

Confirmed on the unit. `handover.sh on` run twice: the second was a no-op (the stock imager PID did not change). The full session (connect,
status, view 5 frames, stack working, events) passed; a connect made a few seconds after `on` was refused while stock was still starting.
Off again, hand-over off, wheel open. The fixes: one in-order camera worker per client, one deadline and a 64-element cap per batch, the event hub
delivering outside its lock. Their tests are host tests (`blackbox.rs`, `events.rs`); the unit run shows no regression, not the failure cases.
