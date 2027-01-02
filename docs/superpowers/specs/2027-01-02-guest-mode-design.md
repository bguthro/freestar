# Guest mode and the master client in the front (D12, D13)

**Why.** Stock lets one master control the scope while up to seven guests watch. Behind the front every client reaches the stock imager from
`127.0.0.1`, which stock never treats as a guest, so its guest mode has no effect and `master_cli` is refused (200). The front sees the real
addresses, so the front has to keep this state. Behavior: `validation/imager-request-surface.md` (Guest table, Guest mode) and the seestar-spec
rules R35 to R39.

## Approaches

1. **The front owns the switch, the roster and the master (picked).** Works the same with or without the stock imager.
2. Let stock see real client addresses (transparent proxying) and keep stock's own guest mode. Needs kernel support we do not have, and ties
   the feature to the stock imager, which is being replaced.

## Behavior

- **Who.** A client is its `cli_uuid`; until it sends one, its address. A new connection takes the uuid of another from the same address.
  A connection is listed once it has verified. Connections from the unit itself are never guests and are not listed.
- **Switch.** `set_setting {"guest_mode"}`, kept across restarts (a flag file). On makes the caller master. Off is the master's (a guest cannot
  send it) and closes every other external connection. Sending the current value fails (207).
- **Master.** The first external client while guest mode is on. `master_cli` true/false claims and releases: 210 with guest mode off, 200 from
  the unit itself, 300 while another is master. When the master's last connection closes, its address is remembered (in memory only) and gets
  the role back if it returns while there is no master.
- **Guests** get `get_device_state`, `get_phone_list`, `set_setting` (identity members only, else 109), `test_connection`,
  `iscope_get_app_state`; anything else 103, and nothing reaches a daemon or stock. They receive events.
- **Replies.** `get_phone_list` is the front's (one entry per external address). `get_device_state` gets `client {connected, master_index,
  is_master}` while guest mode is on; `get_setting` gets the front's `guest_mode`. Each change sends every external client its own `Client` event.
- **Cap.** 8 connections in guest mode, else `max_clients` (2).

## The other ports (D117)

The guider (4400, serial bridge 4030 and 4040), Alpaca (11111) and stock's 4701 (no guest mode there, in stock either) take commands the front
never sees. Approaches: **a firewall rule per port, fed by the front (picked)**: one place, covers the stock imager, no daemon changes; or each
daemon checking who the master is, which cannot cover 4701. While guest mode is on only the master's address gets in (none while there is no
master; another connection from that address too, whatever its uuid). The app dials none of these ports (seestar-spec `transport/ports.md`).
Stock's guider gives a guest a small table instead of refusing; we refuse.

## Checked on a unit (2027-01-02)

Two test clients from one computer, told apart by `cli_uuid`: refusals 103, 300 and 109 for the guest, `client` in `get_device_state`, release and
claim, and the old master closed when guest mode went off. Not tried: the Seestar app, and clients at two addresses.

The other ports (D117), same day: with the testing computer as master, 4030, 4040, 4400, 4701 and 11111 opened; with no master all five were
refused and a connection already open on 4400 was reset, also after a front restart (the flag is kept); they opened again on a claim, and no rule
was left after guest mode went off. Not tried: a second computer.

## Differences from stock

Address, not MAC, groups connections and restores the master (one LAN: the same thing). The cap counts connections, not addresses, as the front
already did. A batch from a guest is refused whole, as is one carrying `guest_mode`, `master_cli` or `cli_*`. A guest's requests go on written anew. 
