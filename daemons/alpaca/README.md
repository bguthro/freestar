# freestar-alpaca

Freestar's own ASCOM Alpaca server, from the public specification (https://ascom-standards.org/api/); nothing from ZWO's server. Design:
`docs/superpowers/specs/2026-12-31-alpaca-design.md`.

**Status: being built (stage 1 plan). Discovery, management, the switch and the telescope are host-tested; it is not yet in the image or run on a unit.**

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
guider's `scope_pulse_guide` with the guide rate of its axis (0.1 to 1 x sidereal, default 0.5). While a `MoveAxis` rate runs tracking is off
(the mount does not move the tracking axis as told with it on) and put back after; `Tracking` reads as it was before. The daemon renews a rate
every 4 s and stops it when the client has asked nothing for 30 s. Not implemented: alt-az slews, `FindHome`, `SetPark`, pier side, rate offsets.
