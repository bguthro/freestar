# A stack daemon with no tiles, and a stream start the sensor refuses (2026-12-24)

OBSERVED on a Seestar S50 (not the maintainer's unit), indoors, parked, hand-over off. The unit has no solver tiles: nothing was ever
built for it, so `/boot/Image/freestar/solver/` does not exist.

## The stack daemon on a unit with no tile index

| release | `sudo systemctl start freestar-stackd` |
|---|---|
| before the fix | the daemon exited 2 (`tile index read failed: No such file or directory`) and systemd started it again every 2 s; the restart counter read 57 when it was stopped |
| with the fix (`0.3.1-929`) | active, `NRestarts=0`; the journal has one line, `no tile index in /boot/Image/freestar/solver: frames are solved by astrometry.net alone`; the control socket answered `get_calib_frame` |

A frame solved through astrometry.net on this unit was not seen: the scope was parked indoors.

## A stack start refused 207 after a short stream

Seen first while bias and flat frames were tried (a stack start refused 207 three times in about fourteen). The stack daemon's
reply only says 207, so it now logs the reason; with that and the camera service's `FREESTAR_CAPTURE_DEBUG` line:

| what | seen |
|---|---|
| the round | a flat run (ten 10 ms frames), `get_calib_frame`, then `iscope_start_stack` at 1 s, stop, clear |
| the stack daemon's line | `camera open failed at 1000000 us: capture_failed` |
| the camera service's line, at the same second | `ioctl 0xc008561c failed: Input/output error (os error 5)`: `VIDIOC_S_CTRL`, the first control write of the new stream |
| the kernel log | the previous stream's `stopping finished` about 1.5 s before; the failed start shows the black-offset lines and no `stream on`; the next start, 1.7 s later, streams |
| how long the refused start took | 420 to 470 ms (a start that works: about 1150 ms) |
| how often, before the fix | 8 of 30 and 6 of 20 rounds; 0 of 30 when the flat run took nine frames instead of ten, so it is a matter of when the start falls after the stop |
| with the fix (`0.3.1-931`: the controls written again, up to five times, 200 ms apart) | 0 of 40 rounds refused, while the sensor refused 14 control writes in those rounds |

Why the sensor refuses the write then is not known (the driver's power state after a stream stops is a guess, not seen). The retry
does not depend on the reason.

After the runs the stock world was started again, `test_connection` answered, the wheel read 1, and the test files were removed.
