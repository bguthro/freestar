# freestar-discovery

Freestar's open replacement for the stock imager's LAN discovery reply: the phone app broadcasts one
JSON line, `{"id":N,"method":"scan_iscope","params":""}`, to **UDP 4720** and lists whatever answers.
Design: `docs/superpowers/specs/2026-12-07-discovery-daemon-design.md`; plan:
`docs/superpowers/plans/2026-12-07-discovery-daemon.md`. Behaviour comes from `seestar-spec`
(`spec/app-scan.md` rules R1 to R20a, `catalog/discovery/`), with the rule numbers in the code's
comments. Two recorded exceptions to the spec-only rule, both approved by the owner on 2026-12-07:
the board strings used to recognise a model, and the settings path names
`setting2/imager/connect_lock/{is_enable,password}`.

Status: built, host-tested, and run on the unit 2026-12-07 (bind-first, parity with the stock reply, hostile datagrams, restarts, phone app, connection lock); see `docs/validation/updates.md`.

## What it does

- Binds `0.0.0.0:4720` (no `SO_REUSEADDR`: if something else holds the port it retries and never
  shares) and sends `READY=1` only after the bind.
- One line reader is shared by all senders (R15); only the exact, case-sensitive method
  `scan_iscope` is answered, unknown methods get silence (R16); the reply is one datagram from the
  listening socket to the request's source (R18, R19), with no terminator.
- Reads every source per request: `sn` from the licence file, `ssid` and `serc` from the AP
  configuration (only those two lines), `bssid` from the AP interface, the connection lock from the
  settings file, `tcp_client_num` from `/proc/net/tcp*`, and the model from the device tree via
  `/usr/lib/freestar/models.json`. A field with no source is left out; no `sn` means no reply.
- Writes nothing (R20a). Never logs a secret.

## Deliberate deviations

- A line that is not JSON gets no reply (the spec allows a code 101 reply); a reply would only
  amplify junk. At most 8 replies per datagram.
- `password` is sent only when the lock is enabled and a password is stored; ZWO's built-in default
  is never sent.
- `is_verified` is a presence check of the licence, not ZWO's cryptographic verification.

## Run it by hand

`cargo run -- --listen 127.0.0.1:4720 --license F --ap-conf F --bssid F --settings F --tcp F
--tcp6 F --device-tree F --models F` (every path has the unit's real location as its default).
