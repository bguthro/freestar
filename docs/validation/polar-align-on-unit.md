# The app's polar alignment on the unit (D09)

Under the hand-over, 2026-12-27. No alignment has solved a frame yet (cloud, then indoors), so the error figures and their signs are unproven.

- **Seen:** the app's start runs the goto, turns tracking off, and after failed solves turns the RA axis to other points.
- **Cancel:** the app's button sends `pause_polar_align`, not `stop_polar_align` (read from the session recorder). Release 991 did not handle
  it: it went to the stock imager, which answered 0, and the run carried on. The same night the app also repeated `clear_az_state`, refused
  by our guider with 103, and could not park.
- **Fixed and seen:** release 996, indoors: cancel leaves the run and the app works on.
- Loopback port 4700 on the unit reaches the stock imager, not the front: `rpc.py` cannot test a method the front answers.
