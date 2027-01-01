# freestar-alpaca

Freestar's own ASCOM Alpaca server, from the public specification (https://ascom-standards.org/api/); nothing from ZWO's server. Design:
`docs/superpowers/specs/2026-12-31-alpaca-design.md`.

**Status: all five devices are run indoors on a unit (`docs/validation/alpaca-on-unit.md`); run from N.I.N.A. (PINS) on the sky.**

    freestar-alpaca [--config FILE] [--control SOCKET] [--http ADDR:PORT] [--discovery ADDR:PORT]

- **Switch.** Nothing listens on the network until it is turned on. Off closes the listeners and every open connection, after stopping what a
  client set moving. It is kept in `/home/pi/freestar/alpaca.json` with the guide rates, the site's elevation and the device's id.
- **Taking over.** At start it asks the stock imager (loopback 4700) whether its own Alpaca server is on; if so it tells stock to switch
  it off and turns ours on (unless the switch was set through the front since start). Turning the hand-over off later leaves stock's switch off.
- **Control socket** `/run/freestar-alpaca/alpaca.sock` (0660): `get_setting` (`alpaca_enable`, `exposing`), `set_setting {"alpaca_enable":bool}` and `hold` (no new exposure for 3 s), one JSON line each way.
- **Network, while on:** HTTP on TCP 11111 (`/management/...`, `/api/v1/<telescope|camera|focuser|filterwheel|switch>/0/...`), discovery on UDP 32227. No authentication, as
  Alpaca has none. At most 16 connections, the one quiet longest closing to make room; requests are limited to 8 KiB and 10 s. A read asked of a guider that has restarted is asked again; a command is not.

## The telescope

`ITelescopeV3`, a client of the guider on `127.0.0.1:4400` (`src/telescope.rs`, `src/guider.rs`). Coordinates of date. A slew is a plain mount
slew. `Unpark` opens the arm. While parked, slews, syncs, `MoveAxis`, `PulseGuide` and `AbortSlew` are refused. `PulseGuide` passes to the
guider's `scope_pulse_guide` with the guide rate of its axis (default 0.5 x sidereal; 0.1 to 0.9 in RA, to 1 in declination). Not implemented:
alt-az slews, `FindHome`, `SetPark`, pier side, rate offsets. `Tracking` reads true during a goto. A synchronous slew that ends more than a degree
from its target is an error. `Unpark` right after a park waits for the mount to stop.

- **`MoveAxis`.** Tracking is off while a rate runs (the mount does not move the tracking axis as told with it on) and put back after
  (the guider refuses that for a moment after the stop, so it is asked again for up to 3 s);
  On a wedge a positive primary axis rate moves east (toward larger right ascension), as N.I.N.A.'s East button expects.
  `Tracking` reads as it was. The rate belongs to the `ClientID` that set it: another client's `MoveAxis` is refused (its stop is not). It is
  renewed every 4 s and stopped after 30 s without a request from that client. A renewal cannot restart a rate: one ended by the app or a guard
  stays ended, and tracking then stays off.
- **Several clients.** Each `ClientID` connects and disconnects by itself; a disconnect stops only its own rate.
- **Site and clock** are the app's: the Sun guard rests on them. A write that matches (0.5 degrees, 60 s) is accepted, another refused, and
  neither reaches the mount. `SiteElevation` is only stored.
- **Switch off** stops what Alpaca set moving, leaves the app's motion alone, and starts nothing until it is on again.

## The camera

`ICameraV3`, a client of `freestar-camerad` (`src/camera.rs`). 1080 x 1920 pixels of 2.9 um, turned as the saved FITS files are (GRBG: sensor
type RGGB with `BayerOffsetX` 1), 12 bits shifted left by 4. Exposures to 600 s, gain on the app's 0 to 400 scale (default 80), subframes, no
binning, abort. The image is sent as `ImageBytes` (UInt16), or as JSON to a client that does not ask for that.

- **The app has priority where it already is.** While its view or a stack holds the camera (camerad does not answer a ping within 1 s),
  `StartExposure` is refused. While an Alpaca exposure runs, the front answers the app's camera, wheel and focuser requests busy. While the app
  is starting a stack, going to a target, polar aligning or running a plan (waiting for its window too), `StartExposure` is refused: the
  front sends `hold` twice a second, so there is a gap of up to half a second at the start (host-tested).
- **`Light` false** turns the filter wheel to the dark slot and back.
- An exposure takes its time plus about 1.5 s (seen on the unit at 1, 5 and 15 s). Right after an abort the next `StartExposure` waits for the
  sensor to stop (up to 1.8 s seen).
- Abort, the last client's disconnect and the switch off cut the camera connection and put the wheel back.
- The sensor temperature is the stock imager's reading; there is no cooler.

## The focuser, filter wheel and dew heater

- **Focuser** (`IFocuserV3`): absolute, 0 to 2600, over `freestar-opticsd`. No temperature compensation.
- **Filter wheel** (`IFilterWheelV2`): `Dark`, `IR cut`, `Light pollution`; position -1 while it turns.
- **Switch** (`ISwitchV2`): one, the dew heater, 0 to 100 percent (0 is off). It is the stock imager's output, so the app's heater control
  shows the same state. Nothing turns it off when a client leaves.
