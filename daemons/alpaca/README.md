# freestar-alpaca

Freestar's own ASCOM Alpaca server, from the public specification (https://ascom-standards.org/api/); nothing from ZWO's server. Design:
`docs/superpowers/specs/2026-12-31-alpaca-design.md`.

**Status: being built (stage 1 plan). Discovery, management and the switch are host-tested; there is no telescope yet, and it is not in the image.**

    freestar-alpaca [--config FILE] [--control SOCKET] [--http ADDR:PORT] [--discovery ADDR:PORT]

- **Switch.** Nothing listens on the network until it is turned on. Off closes the listeners and every open connection, after stopping what a
  client set moving. It is kept in `/home/pi/freestar/alpaca.json` with the guide rates, the site's elevation and the device's id.
- **Control socket** `/run/freestar/alpaca.sock` (0660): `get_setting` and `set_setting {"alpaca_enable":bool}`, one JSON line each way.
- **Network, while on:** HTTP on TCP 11111 (`/management/...`, `/api/v1/telescope/0/...`), discovery on UDP 32227. No authentication, as
  Alpaca has none. At most 16 connections; requests are limited to 8 KiB and 10 s.
