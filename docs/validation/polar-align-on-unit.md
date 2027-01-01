# The app's polar alignment on the unit (D09)

Under the hand-over, 2026-12-27. No alignment has solved a frame yet (cloud, then indoors), so the error figures and their signs are unproven.

- **Seen:** the app's start runs the goto, turns tracking off, and after failed solves turns the RA axis to other points.
- **Cancel:** the app's button sends `pause_polar_align`, not `stop_polar_align` (read from the session recorder). Release 991 did not handle
  it: it went to the stock imager, which answered 0, and the run carried on. The same night the app also repeated `clear_az_state`, refused
  by our guider with 103, and could not park.
- **Fixed and seen:** release 996, indoors: cancel leaves the run and the app works on.
- Loopback port 4700 on the unit reaches the stock imager, not the front: `rpc.py` cannot test a method the front answers.

## On the sky, 2026-12-28 (a contributor's unit)

Under the hand-over, EQ on a wedge aligned roughly by eye, driven from the app by its owner. Main at `d1c673b` and then the same with the
fix below. Directions and figures are the owner's, by eye and from the app; the solve counts are from the stack daemon's log.

- **The turns went west.** The run went to its start west of the meridian and then turned further west, where stock turns east across
  the meridian. Afterwards the mount's own right ascension read far west of the start. The front asked `scope_move_left_by_angle` for a
  positive angle; the guider sends that as the timed move east (`:MTe02#`), which turns the telescope west.
- **Fixed and seen:** the front asks the negative angle. On the next run the owner saw both turns go east.
- **A run with no stars:** one run (20:13 local) failed all 23 of its solves, most with 0 to 7 stars in the 2 s frame, and ended. The
  same procedure a little later, begun from a slightly different arm position, measured: 5 failed solves in the log for the whole run.
- **The figures:** the first error read a couple of degrees, and turning the wedge's knobs brought it down to a fraction of a degree.
- **Not settled:** whether each figure moves the way the app's arrow says. The owner thinks so, but is not sure east and west were
  not swapped; to be looked at again.

Also seen that night, not polar alignment's:

- A star autofocus started from the app stops the live view (the stack daemon takes the camera) and nothing starts it again: the
  preview stays stopped until the view is left and entered. The sweep itself ran (30 s, 1357 to 1757) and went back to where it began.
- The app showed nothing while that sweep ran (D57: the app's graph has not been seen).
- After a power cycle in EQ the guider says `eq`, and the stock imager's own `get_device_state` says `equ_mode: false`; the unit's LED
  showed alt-az. A park to EQ sent again did not change stock's value. The app, behind the front, showed EQ (D95's fix).
  Cause and fix (2027-01-01): stock asks the mode once, before the mount answers (519); the guider now announces it once the mount
  does, and after a reboot stock said `equ_mode: true` and the LED was green.


## On the sky, 2026-12-30 (the maintainer's unit)

Build 0.4.0-32-g5bde87d, hand-over on, EQ on a wedge, the wedge already aligned by its owner. A full run driven by a test client through the
front: the goto, both turns and the figures, with no knob turned. A `{"restart": false}` reading a few minutes later answered `complete`
with both figures under half a degree. This is the first run to solve on this unit. It does not settle which way each figure moves (D09).

Seen on the way: the front closes a client that sends nothing, so a test client must send heartbeats as the app does, or it misses the
events while the run goes on.

**The figures' direction is confirmed** (the maintainer, 2026-12-30, turning the wedge's knobs from the app on this unit): each figure
moved as the app's arrow said.

## Against an independent fit (2026-12-31)

The same build measured the wedge twice within minutes, no knob turned: the app's procedure driven through the front, then three solves with
only the RA axis turned and a circle fitted through them (host code of the session, no refraction). The two agreed within a few arcminutes in
height and in azimuth. An earlier night's disagreement with another tool (D113) was not reproduced.
