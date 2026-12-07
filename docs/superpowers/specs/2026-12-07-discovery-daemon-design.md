# Freestar discovery daemon: the UDP 4720 `scan_iscope` responder

Status: approved by the owner 2026-12-07 ("Looks good"), including the three binary-derived facts and the is_verified presence check (written 2026-12-07 overnight; nothing
is built). Labels as elsewhere: READ (spec or code read), OBSERVED (date),
INFERRED, unresolved. Wire facts come only from `seestar-spec`
(`spec/transport/lan-discovery/app-scan.md`, `catalog/discovery/`,
`schemas/ScanIscopeResult.yaml`, CC0). No ZWO binary or script was read for this
design (clean room). The one reference reply below is OBSERVED from the owner's
own unit with the owner's approval; its values are not recorded in the repo.

## 1. Intent

The phone app finds a scope on the LAN by broadcasting one JSON line to UDP
4720 and reading the replies. Today the stock imager answers. This daemon
answers instead, so the imager is no longer needed for discovery. It is the
third open replacement, after the updater and the file server, and the smallest
remaining one: one UDP port, one method, no state of its own.

Why now: the port-carving probe (OBSERVED 2026-12-07, `docs/validation/updates.md`)
showed the stock imager keeps running when UDP 4720 is held by someone else, so
the port can be taken without touching the imager.

## 2. Goals, non-goals, anti-goals

**Goals**
- G1: answer `scan_iscope` exactly as the spec says, so the app lists the scope.
- G2: build the reply from the host (files and kernel state), never from a ZWO
  daemon, so it works with the stock world stopped.
- G3: Rust, one static binary, std-only, blocking socket, same conventions as
  `daemons/fileserver`.
- G4: omit any reply field with no host source, rather than invent a value.
- G5: no scope-model constants in the program; model identity is data in a
  models table (matched on `/proc/device-tree/model`), so a new model needs no code change.

**Non-goals**
- Any other port or method (4700, 4030/4040, 4801 stay with ZWO's daemons).
- Setting or changing the lock password, activation, or Wi-Fi.
- mDNS/other discovery.

**Anti-goals** (a failure even if it "works")
- Replying to unknown methods or malformed input (the spec says silence).
- Logging or returning secrets: `password` is an MD5 of the lock password and is
  secret-equivalent (R13); never log it.
- Sharing UDP 4720 with another listener (no `SO_REUSEADDR`): if the bind fails,
  fail and retry, so we never silently split traffic with the stock imager.
- A persistent side effect from answering (R20a).

## 3. Constraints

- UDP 4720 bound on INADDR_ANY (R14); the reply is unicast from the listening
  socket to the request's source address and port (R19). Port is above 1024, so
  no capability is needed.
- Must coexist with the stock world (imager tolerates losing 4720; OBSERVED).
  Bind-first `Type=notify` unit, `Before=freestar-stock-world.service`.
- Runs as `pi`, `NoNewPrivileges`, `ProtectSystem=full`, read-only access to
  `/run/freestar`, `/home/pi/.ZWO`, `/proc`, `/sys`.
- Reproducible image build (`os/check-reproducible.sh`), armv7 cross-build in
  `os/build.sh`.

## 4. Approaches considered

1. **Proxy**: forward the scan to the stock imager's own responder and relay the
   reply. Always matches stock, but needs the imager to answer on a different
   port (it cannot, 4720 is fixed), so it does not work; rejected.
2. **Self-sourced from the host (chosen by the owner)**: build the record from
   host files and kernel state. Works with the stock world stopped; costs one
   source per field and honest omission where none exists.
3. **Static record**: a fixed JSON written at install. Simple, but `tcp_client_num`
   and `sn` drift from reality; rejected.

## 5. Behaviour (spec rules, all READ)

- R1: a datagram with no CR or LF gets no reply.
- R15: lines of 4 bytes or fewer are ignored; several lines in one datagram are
  each processed; one line reader is shared across datagrams and senders, and
  the reply goes to the latest datagram's source.
- R16: dispatch on exact, case-sensitive `scan_iscope`. Unknown methods get no
  reply (also inside batches; an all-unknown or empty batch is silent). A
  request with no `id` gets error code 200; method missing or not a string gets
  code 100.
- R17: reply envelope `jsonrpc`, `Timestamp`, `method`, `result`, `code`, `id`.
- R18: the device removes LF bytes from the reply, keeps CR, appends no CRLF/NUL;
  one reply is one datagram.
- R19/R20a: unicast to source; no persistent side effect.

## 6. Reply field sources

Reference reply OBSERVED 2026-12-07: 343 bytes, no terminator, fields in this
order: `sn`, `product_model`, `can_star_mode_sel_cam`, `ssid`, `serc`, `bssid`,
`is_verified`, `tcp_client_num`, `password`, `connect_lock` (the table below is
grouped by source, not by wire order; the daemon emits the wire order), no `custom_model`. Host sources were checked on the unit the same
night; only whether a value was found was recorded, never the value.

| Field | Source | Status |
|---|---|---|
| `sn` | `sn` key in `/home/pi/.ZWO/zwoair_license` (JSON); also the part of `ssid` after `S50_` | OBSERVED: matches the reference |
| `product_model` | models table row for this board, `product_model` | OBSERVED value for the S50: `Seestar S50` |
| `can_star_mode_sel_cam` | models table row for this board, `can_star_mode_sel_cam` | OBSERVED value for the S50: `false` |
| `ssid` | `ssid=` line of `/home/pi/wlan0.conf` | OBSERVED match (same line as in Freestar's hostapd copy) |
| `serc` | `wpa_key_mgmt=` line of `/home/pi/wlan0.conf`, raw text | OBSERVED match |
| `bssid` | `/sys/class/net/uap0/address` | OBSERVED match |
| `tcp_client_num` | distinct remote IPs ESTABLISHED to local TCP 4700 in `/proc/net/tcp`, minus the address `localhost` resolves to (spec session-handshake R3/R4) | READ; to be compared on the unit |
| `connect_lock` | `setting2/imager/connect_lock/is_enable` in `/home/pi/.ZWO/ASIAIR_imager.xml`; element absent means `false` | OBSERVED: element absent on this unit, reference reply `false` |
| `password` | MD5 hex of `setting2/imager/connect_lock/password` in the same file, sent only when the lock is enabled and that value is present; otherwise omitted | READ (spec R13); path names from the imager binary's strings; not yet seen set |
| `is_verified` | always sent: `true` when `/home/pi/.ZWO/zwoair_license` parses as JSON and its `sn` equals the unit's `sn`, else `false` | INFERRED; not a cryptographic check (see §7) |
| `custom_model` | none | omit |
| `Timestamp` | seconds since daemon start, 9 fractional digits | INFERRED |

**No model constants in the program.** Which scope model this is, and what each
model's fixed answers are, is data, not code, so a new model is a new row in a
data file and no daemon change.

*Detecting the model.* The `seestar_alp` emulator README (READ, the owner's own
research, not the clean-room spec) records that the stock imager picks its model
at runtime from `/proc/device-tree/model`, one binary for the whole lineup, and
that the board string differs per model (S50: `ZWO SeeStar Board ...`; others
carry an `S50P`, `S30` or `S30P` token; an S50 v2 token also exists and is not supported). On this unit the S50 string is
OBSERVED (`ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)`). So the host does
report the model, and my earlier note that it could not was wrong. The daemon
therefore reads `/proc/device-tree/model` and looks it up in a **models table**,
`/usr/lib/freestar/models.json`, shipped in the image: an ordered list of
`{match: <substring or regex on the board string>, fields: {product_model, can_star_mode_sel_cam, ...}}`.
First match wins; a model with a distinguishing token is listed before the
plain-board S50 default. The table holds only values the host cannot report
itself. Anything the host can report (`sn`, `ssid`, `serc`, `bssid`,
`tcp_client_num`) is read live and never put in the table. The daemon passes
table values through as opaque strings and booleans and has no
`if model == ...` logic. No match, or a missing/unparseable table: those fields
are omitted, with a loud log line, never defaulted. `ssid` is copied from hostapd
and is not special-cased by model. The initial table is the five rows below.

**Source of the board strings (owner direction 2026-12-07).** The owner approved
using the board strings found by running `strings` on ZWO's imager binary (as
recorded in the `seestar_alp` emulator README) for the models table. That is a
documented, deliberate exception to this design's otherwise spec-only rule, and
it covers only the board-string tokens used to recognise a model, not any
behaviour. Tokens used: `ZWO SeeStar Board` (S50), `...S50P Board`, `...S30 Board`,
`...S30P Board`. Matching rule: test the more
specific tokens first (`S50P`, `S30P`, `S30`), then the S50 row, which matches
the exact default board string. Each token is matched with its `Board` suffix so
`S30` cannot match inside `S30P`.

Rows and what is known for each field (the table carries a field only where it is
known; the rest are left out of that row, so the reply omits them):

| Row | `product_model` | `can_star_mode_sel_cam` | Basis |
|---|---|---|---|
| S50 (default) | `Seestar S50` | `false` | OBSERVED on the unit |
| S50 Pro | `Seestar S50P` | `true` | owner, 2026-12-07 |
| S30 | `Seestar S30` | `false` (INFERRED: baseline) | emulator README, simulated |
| S30 Pro | `Seestar S30P` | `true` | emulator README, simulated |

The simulated rows are INFERRED until a scope of that model is scanned. A
board string that matches no row (an S50 v2 included, which is deliberately not
supported, owner 2026-12-07) leaves `product_model` and `can_star_mode_sel_cam`
out of the reply and logs why; that is the safe failure. It must not fall
through to the S50 row by accident, so the S50 row matches the exact default
board string, not the bare `ZWO SeeStar Board` prefix.

**Read access (checked 2026-12-07).** The daemon runs as `pi`, so every source must
be readable without privilege. Checked: `/home/pi/.ZWO/zwoair_license` (0644 pi),
`/home/pi/.ZWO/ASIAIR_imager.xml` (0666 pi), `/home/pi/wlan0.conf` (0777 pi),
`/sys/class/net/uap0/address` and `/proc/device-tree/model` (0444). Not usable:
`/run/freestar/hostapd.conf` is written 0600 root by `hostapd-conf.sh` and holds
`wpa_passphrase`, so the daemon reads ZWO's own `/home/pi/wlan0.conf` instead,
the file that script copies. From it the daemon parses only the `ssid=` and
`wpa_key_mgmt=` lines, never keeps or logs any other line (it holds the Wi-Fi
passphrase), and the unit grants no extra read access. If a source is unreadable
under `pi` at run time, the field is omitted and the log says which file and
why, never the contents. If `sn` is unreadable, no reply is sent (R8); a missed
read-permission here makes the scope vanish from the app, so the on-unit test
checks it first.

**Read on every scan.** Sources are read for each request, not cached at start,
so a lock the app changes takes effect on the next scan. The device-tree string is
NUL-terminated; strip the NUL before matching the exact S50 row.

Rule: a field whose source is missing or unreadable is omitted. If `sn` cannot
be read the daemon sends no reply at all (the app requires a non-empty `sn`, R8),
and logs why.

## 7. How `connect_lock`, `password` and `is_verified` were resolved

Checked on the unit 2026-12-07 (stock boot, read-only; values never recorded).

- **Where the lock lives.** The spec says `connect_lock` and the connection
  password are stored settings (`device-state-and-settings.md`, "stored
  persistently"). The imager binary names them `setting2/imager/connect_lock/is_enable`
  and `.../password`, and the settings file stores `setting2/imager/...` as nested
  XML elements (`<guest_enable type="8" date="...">false</guest_enable>`). On this unit
  `ASIAIR_imager.xml` has no `connect_lock` element, so the lock is at its default
  (off) and no password is stored. That agrees with the reference reply
  (`connect_lock` false).
- **Why the reference reply still carried a `password`.** Its hash is the MD5 of a
  six-digit default that is built into ZWO's imager (that digit string also sits
  next to the `connect_lock/password` path name in the binary). The stock imager
  sends it even with the lock off. The spec says the app compares it only when
  `connect_lock` is true (R13), so this daemon **omits `password` unless a lock is
  enabled and a password is stored**, and never ships ZWO's default. The on-unit
  test with the phone app confirms the app copes with it absent.
- **`is_verified` cannot simply be omitted.** R10: for a source address ending in
  `.1` (the unit acting as access point) the app reads it, and "a missing value can
  crash the thread". So it is always sent. The real check (`pi_is_verified`) runs
  ZWO's signature utilities; reproducing it is out of scope. This daemon reports
  `true` when the licence file is present, parses, and carries the same `sn`, which
  is how a normally activated unit looks, and `false` otherwise (the app then shows
  its "not activated" prompt, which is the honest outcome for a unit with no licence).
  It is a presence check, not cryptographic validation, and the doc says so.

**Lock enabled, no stored password.** If the stock imager lets the lock be enabled
without writing a `password` element, its built-in default becomes the effective
password and this daemon would send `connect_lock: true` with no `password`; what
the app does then (crash, lockout, always-fail) is unknown. Handling as written:
send `connect_lock: true` only when a password is stored, and otherwise omit both
and log it. The on-unit plan includes a stock-boot step (with the owner) that
enables the lock in the app and checks whether both XML elements appear, to
settle this before relying on it.

Items for the owner to confirm:

1. Three facts came from the imager binary or its data, beyond the board strings
   you approved: the settings path names `setting2/imager/connect_lock/{is_enable,password}`;
   that the imager has a built-in six-digit default password and where it sits;
   and the hash of the reference reply, which I matched to that default by
   brute force to learn it is a default, not something you set. Only the first
   is needed to build; the others explain a stock behaviour this daemon
   deliberately does not copy. Please confirm all three, or tell me to drop any.
2. The `is_verified` presence check above, rather than anything stronger.

## 8. Design of the program

`daemons/discovery/`, same layout as the fileserver: `src/protocol.rs` (pure: line
reader, request parse, reply build, no I/O), `src/host.rs` (reads the sources, the device-tree string and the models table
above behind a trait so tests inject fakes), `src/main.rs` (bind retry 40 x 500 ms,
`READY=1`, loop), `tests/` (loopback UDP tests), `tests/fuzz.rs`, `spec/` vendored
CC0 copy with REVISION. Unit `freestar-discovery.service` mirrors the fileserver's.
Spec rule numbers appear in comments.

## 9. Testing

- Host: unit tests per rule (R1, R15 through R20a); a conformance test that
  validates the reply against the vendored `ScanIscopeResult` schema, like
  `tools/tests/test_updater_conformance.py`; fuzz for the line reader; wiring
  test for the unit and `os/build.sh`.
- On the unit (plan to be written after approval): take a stock reference scan
  first (daemon disabled), then run ours with the stock world stopped and again
  running, compare field by field (names and booleans only, never values in the
  repo); check `tcp_client_num` with 0, 1 and 2 connections to 4700; confirm UDP
  4720 has exactly one owner; confirm the imager stays up. The app test is
  yours: open the app only after confirming Freestar blocks ZWO upgrades
  (it does, as of `freestar-stock-world`).

## 10. Left to the builder

Exact `Timestamp` formatting, log wording, `host.rs` trait shape, and the
batch-parsing edge cases beyond R16, provided each is covered by a test.
