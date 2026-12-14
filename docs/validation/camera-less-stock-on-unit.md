# Stock's imager without its camera nodes, on the unit (2026-12-14)

The hinge of the 4z switch-over design (`superpowers/specs/2026-12-14-switch-over-design.md`): can ZWO's imager keep running and answering when the
camera is not its to open, so Freestar's daemons can own the camera beside it?

## What was run

Release 0.3.1-372, Freestar boot, no camera work in progress. `freestar-stock-world` stopped; `stock-world.sh mount` run by hand; the camera nodes
deleted from the world's private `/dev` (`video*`, `media*`, `v4l`, `v4l-subdev*`; the host's own nodes untouched); then `stock-world.sh run` inside a
transient `Type=oneshot` / `RemainAfterExit` unit (as the real service is), left for 150 s and probed over 4700 from the unit. Restored afterwards by
stopping the unit, `stock-world.sh stop`, and starting `freestar-stock-world`; the camera nodes were back in the world's `/dev` and the wheel read 1.
The first attempt used a plain transient unit; systemd killed the daemons when `asiair.sh` exited, which says nothing about stock.

## What was seen

- The imager started within 5 s and kept one PID (1265) for the full 140 s checked every 10 s; six ZWO daemons stayed up. No restart, no crash loop.
  Each run leaves one `crash_imager_<time>` directory under `/tmp/zwo/log`; that is stock's own log archive at start, not a crash.
- It answered `test_connection`, `get_device_state`, `scope_get_equ_coord` (RA 1.65, Dec -42.30), `get_wheel_position` (1), `get_setting` and
  `get_view_state`, with live compass, level, focuser (state idle, step 1563), battery temperature (17) and settings fields.
- Its log shows its normal start-up and notifications (`PiStatus`, compass calibration messages), not camera errors.

## What this settles, and what it does not

Settles: approach A of the design is possible. Stock's imager runs camera-less and keeps answering the mount, wheel, focuser, status and settings methods.

Not yet seen: whether stock refuses a mount move or the filter wheel while it has no camera (no slew or wheel move was made in this spike); what
stock's own `get_device_state` and view-state camera fields say when the camera is missing (to merge them with Freestar's); what the imager does
if the app calls a camera method (the front will not send those to it); and that the camera nodes stay hidden across a stock-world restart in the
real service (the hiding has to be built into `stock-world.sh`, not done by hand).
