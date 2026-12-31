# freestar-alpaca

Freestar's own ASCOM Alpaca server, from the public specification (https://ascom-standards.org/api/); nothing from ZWO's server. Design:
`docs/superpowers/specs/2026-12-31-alpaca-design.md`.

**Status: stage 1 (telescope) built and host-tested; in the image, started by the camera hand-over; run indoors on the unit (`docs/validation/alpaca-on-unit.md`).**

    freestar-alpaca [--config FILE] [--control SOCKET] [--http ADDR:PORT] [--discovery ADDR:PORT]

- **Switch.** Nothing listens on the network until it is turned on. Off closes the listeners and every open connection, after stopping what a
  client set moving. It is kept in `/home/pi/freestar/alpaca.json` with the guide rates, the site's elevation and the device's id.
- **Taking over.** At start it asks the stock imager (loopback 4700) whether its own Alpaca server is on; if so it tells stock to switch
  it off and turns ours on. Turning the hand-over off later leaves stock's switch off.
- **Control socket** `/run/freestar-alpaca/alpaca.sock` (0660): `get_setting` and `set_setting {"alpaca_enable":bool}`, one JSON line each way.
- **Network, while on:** HTTP on TCP 11111 (`/management/...`, `/api/v1/telescope/0/...`), discovery on UDP 32227. No authentication, as
  Alpaca has none. At most 16 connections; requests are limited to 8 KiB and 10 s.

## The telescope

`ITelescopeV3`, a client of the guider on `127.0.0.1:4400` (`src/telescope.rs`, `src/guider.rs`). Coordinates of date. A slew is a plain mount
slew. `Unpark` opens the arm. While parked, slews, syncs, `MoveAxis`, `PulseGuide` and `AbortSlew` are refused. `PulseGuide` passes to the
guider's `scope_pulse_guide` with the guide rate of its axis (default 0.5 x sidereal; 0.1 to 0.9 in RA, to 1 in declination). Not implemented:
alt-az slews, `FindHome`, `SetPark`, pier side, rate offsets.

- **`MoveAxis`.** Tracking is off while a rate runs (the mount does not move the tracking axis as told with it on) and put back after;
  `Tracking` reads as it was. The rate belongs to the `ClientID` that set it: another client's `MoveAxis` is refused (its stop is not). It is
  renewed every 4 s and stopped after 30 s without a request from that client. A renewal cannot restart a rate: one ended by the app or a guard
  stays ended, and tracking then stays off.
- **Several clients.** Each `ClientID` connects and disconnects by itself; a disconnect stops only its own rate.
- **Site and clock** are the app's: the Sun guard rests on them. A write that matches (0.5 degrees, 60 s) is accepted, another refused, and
  neither reaches the mount. `SiteElevation` is only stored.
- **Switch off** stops what Alpaca set moving, leaves the app's motion alone, and starts nothing until it is on again.
