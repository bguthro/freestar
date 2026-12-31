# freestar-alpaca: our own ASCOM Alpaca server

Status: draft, for the owner's approval.

## Why

ZWO has stopped developing its Alpaca support (the owner's account), and its server cannot use the camera while Freestar owns it (inferred, not
tried). The owner wants Stellarium and N.I.N.A. to drive the scope.

## Goals

- Stellarium (26.4 or later, its own Alpaca telescope client) points the scope.
- N.I.N.A. runs a session: find the server, slew, focus, choose a filter, take exposures, plate solve and center with its own solver.
- The app's "Seestar Alpaca" switch (`alpaca_enable`) turns ours on and off and reads back the true state.
- The phone app keeps working.

Not goals: ZWO's server's extra pages and update mechanism; dome, rotator, cover, safety monitor, weather and switch devices; guiding through
`PulseGuide`; a web setup page. Not an anti-goal to add a device later.

## Approaches

| | What | For | Against |
|---|---|---|---|
| **A (chosen by the owner)** | a Rust daemon speaking Alpaca, using our daemons | small; raw frames straight from the camera | it needs rules against the app using the same hardware |
| B | a daemon acting as a second app through the front | one place arbitrates | app methods are goto-with-solve and stacking; Alpaca wants plain slews and single frames |
| C | ASCOM's .NET template, as ZWO did | the HTTP layer and stubs exist | a .NET runtime (about 100 MB) and a second language in the image |

## The pieces

- `daemons/alpaca` (`freestar-alpaca`): the Alpaca management and device HTTP API on TCP 11111 and discovery on UDP 32227, per the ASCOM
  specification (https://ascom-standards.org/api/). Clean room: built from that specification only, nothing from ZWO's server.
- It is a client of what exists: the guider (4400 on loopback) for the mount, `freestar-optics` for the focuser and wheel, `freestar-camerad` for
  frames. No new hardware access.
- It runs only under the camera hand-over. With the hand-over off, stock's own server and switch behave as before.

## The app's switch

Under the hand-over the front takes `set_setting {"alpaca_enable"}` (stock is not told, so its server is never started), passes it to the daemon,
and puts the daemon's value into `get_setting` and `get_device_state`, as it does for the light-pollution filter. The daemon keeps the value across
boots and listens on 11111 and 32227 only while it is on; it is off until switched on. A stock server left enabled from before is stopped when the
hand-over starts.

## Devices

**Telescope** (stage 1). Coordinates of date (`equTopocentric`), as the mount reports. Slew, sync, abort, tracking on and off (sidereal, solar,
lunar), park, unpark (opens the arm to the horizon), `MoveAxis` (the guider's per-axis rates), site, time, sidereal time, alignment mode. A slew is
a plain mount slew with no plate solve; N.I.N.A. centers with its own. The guider's Sun guard applies to every motion. No `PulseGuide`.
A `MoveAxis` rate is stopped if the client sends nothing for 30 s, since an HTTP client that dies gives no sign.

**Camera** (stage 2). IMX462 Bayer frames, 1080 x 1920, 2.9 um, as the saved FITS files have them (GRBG, 12 bits shifted left by 4), sent as
Alpaca `ImageBytes`. Exposures to 600 s, gain on stock's 0 to 400 scale, subframes, no binning, abort. A dark (`Light` false) closes the wheel and
opens it again. Sensor temperature, no cooler.

**Focuser and filter wheel** (stage 2). Absolute focuser over its travel; wheel slots Dark, IR cut, Light pollution.

## The app and an Alpaca client at once

- Reading is always allowed by both.
- The camera belongs to whoever is using it: while the app has a view or a stack running, `StartExposure` fails saying the app has the camera;
  while an Alpaca client is exposing, the app's camera starts answer busy, as stock does.
- The mount has no lock, as between two apps today; the guider already refuses a move that would fight a running one.

## Security

Alpaca has no authentication: anyone on the network can move the scope while the switch is on. Stock's is the same. The switch being off closes the
ports. The observing site goes to a client that asks for it, as the standard requires; it is never logged.

## Checking it

Host tests against a fake guider, optics and camera. On a unit, ASCOM's ConformU for each device, indoors where it can be (slews need the owner's
go-ahead and a safe arm), then Stellarium (stage 1) and N.I.N.A. (stage 2) on a clear night.

## Stages

1. The daemon, discovery, the app's switch and the telescope. Stellarium works.
2. Camera, focuser, filter wheel, and the arbitration. N.I.N.A. works.

## Left to the builder

The HTTP server (a small one in the daemon, or what the fileserver already uses), how the daemon talks to each service, the config file's name, and
metrics.

## The owner's to check while reading

- The switch is off until turned on.
- "Whoever is using the camera keeps it", rather than one side always winning.
- Switch devices (the dew heater) are left out.
