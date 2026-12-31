# `freestar-alpaca` on the unit

2026-12-31, indoors, on a wedge, release 0.5.0-11. The maintainer's S50.

## Seen
- The front's `set_setting {"alpaca_enable"}` turns it on and off; `get_setting` and `get_device_state` say so. Off: nothing listens on 11111 or 32227.
- Discovery answers `{"AlpacaPort":11111}`; the management calls and the telescope reads answer.
- Parked: `MoveAxis`, a slew and `PulseGuide` are refused (0x408). A different site or time is refused (0x401).
- `Unpark` opened the arm (to declination 2.5) in about 17 s.
- `PulseGuide`, 2 s at 0.5 x sidereal: north and south +/-15" in declination, east and west +/-15" in the RA coordinate, as read from the mount.
- The guider's `scope_abort_slew` (the app's stop) ended an Alpaca `MoveAxis`; the mount stayed still for the 9 s watched.

## Found
- After tracking had been on and was switched off, an axis move ended by `:Qn#` left the mount reporting a move (status digit 3) with the motor
  stopped, for minutes; `:Te#` was refused (207) and slews, parks and rates with it. `:Q#` cleared it. Either direction, with 1 s or 10 s between
  `:Td#` and the move. `:Q#` after the stop, then `:Te#`, worked. Every `MoveAxis` does this, so the guider now sends `:Q#`.

## With the fix (release 0.5.0-12, same day)
The pulses again, then each through Alpaca:
- A `MoveAxis` whose client went silent stopped by itself; 5 s later it was still, `Slewing` false, tracking back on.
- The switch turned off during a `MoveAxis`: the mount at rest and tracking, both ports closed; on again, nothing moved.
- A synchronous slew 3 degrees in declination arrived within 1" (30" in the RA coordinate, as read).
- `Park` closed the arm, tracking off.

## N.I.N.A. (PINS) connects
2026-12-31, release 0.5.0-12, mount parked. PINS 3.3.0.1069-nightly on a Raspberry Pi 5, same LAN.
- A mount search in Touch-N-Stars listed `Seestar S50` from discovery; connecting succeeded. PINS read parked, not tracking, not slewing,
  and pulse guide, slew and park as available. No motion was commanded.
- Just after PINS started, two API rescans did not list it; the search from Touch-N-Stars later did. Cause not looked into.
- Release 0.5.0-22, same day: PINS also listed and connected the camera (1080 x 1920, 2.9 um, RGGB, gain 80), the focuser (read 1554)
  and the filter wheel (read IR cut). No exposure or move was commanded.
- A 2 s exposure from PINS (not saved) arrived: 1080 x 1920, 16 bit, median 12680, max 44553. It first needed PINS's missing
  `libOpenCvSharpExtern.so` built on the Pi; that was PINS, not this server.

## Camera, focuser, filter wheel and dew heater (stage 2)
2026-12-31, releases 0.5.0-21 and 0.5.0-22, indoors, mount parked, driven over HTTP from another host.
- All five devices are listed. Focuser: moved 30 steps and back. Filter wheel: all three slots and back. Dew heater: 10 then 0, read back.
- Camera: exposures of 1, 5 and 15 s were ready after 2.6, 6.4 and 16.3 s; 1080 x 1920 `ImageBytes`, downloaded in under 1 s. The signal above
  the dark level grew with the exposure. The two green phases of the GRBG pattern read alike. A dark frame read flat and the wheel went back.
  Sensor temperature read.
- Abort: on 0.5.0-21 a start right after an abort was refused as "the app has the camera" (camerad was silent for up to 1.8 s while the
  sensor stopped). On 0.5.0-22 four starts right after an abort were all accepted, in 0.7 to 1.3 s.
- Priority: while an Alpaca exposure ran, the app's `iscope_start_view` was answered 268; while the app viewed, `StartExposure` was refused;
  after the view stopped it worked.

## Not yet checked
The camera from N.I.N.A. itself; red against blue (needs a lit, colored scene or the sky); a subframe; an app stack or plan against an exposure;
ConformU, Stellarium, pulses under stars (smallest step, backlash), alt-az.
