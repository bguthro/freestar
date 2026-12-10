# Stage 1: system methods answered by Freestar (design)

Status: draft for the owner's approval, 2026-12-10 (after the builder check).

## Intent

The aim is that no ZWO code runs on the S50. The imager is the largest piece left, and the roadmap
(`docs/research/imager-roadmap.md`) replaces it in stages. Stage 0, the front for 4700, is done
(`docs/validation/front-on-unit.md`). Every outside request now passes through Freestar on its way to the stock imager.

Stage 1 is the first stage that actually replaces something. Freestar starts answering the imager's system methods itself:
network, power, system, time and location. They need no camera, mount or ISP, so all of it can be built and proven indoors.

## Decisions taken with the owner

- **Take over now, not shadow.** Freestar's answer is the answer the client gets, from the first release of each group.
  It is not a compare-only mode.
- **Approach B: a new daemon, `freestar-system`, behind the front.** The front gets a small routing step (method name → Freestar or
  stock). The new daemon answers JSON lines on loopback, the way the guider does. The front stays the only place that handles crypto.
- **The network group stays with stock in stage 1, and Wi-Fi becomes its own later stage.** On a Freestar boot, the stock
  world still runs Wi-Fi (`wpa_supplicant`, `network.sh`, hostapd). Taking over only part of it would mean two controllers
  driving one radio, or getters that disagree with setters. That later stage replaces the stock network scripts as one piece,
  with the owner present for every change. It adds the `enc1:` field decryption. (Owner, 2026-12-10.)
- **Rejected approaches.**
  - (A) Handlers inside the front: this puts more code in the security boundary that was just reviewed, and a handler bug would take
    4700 down.
  - (C) Methods spread across the existing daemons by domain: this means the most wiring and several new ports, and parity cannot be
    checked in one place.

## Goals

1. `freestar-system` answers every in-scope method (below) with the stock reply shape: the same members, order, types, codes and
   error texts. A client cannot tell the difference.
2. Methods that change state the stock imager still uses are **written through**: Freestar applies the change, and the front also
   passes the request to the stock imager so the imager stays in sync. The client gets Freestar's reply.
3. Parity is proven per method against the live stock imager. It is still running, so the same request can be sent to both and
   the answers compared.
4. A group can be switched back to stock without a new release, by editing a config file, in case one misbehaves.

## Non-goals

- Object lists and plans (43 methods). They drive the scheduler and imaging, so they belong with stage 5.
- Anything in the camera, stacking, solving, focus, mount or alignment groups.
- Guest mode, master and client identity: still deferred (`docs/research/deferred.md`).
- The whole network group: `pi_station_*`, `pi_set_ap`, `pi_get_ap*`, `pi_set_5g`, `set_wifi_country`, `check_internet`,
  `remote_*` and `pi_encrypt`. It stays relayed to stock. Wi-Fi stage: `docs/research/deferred.md`.
- `enc1:` field decryption in the front.

## Anti-goals (a failure even if it works)

- Losing the unit on the network. A Wi-Fi method must never leave the scope unreachable without the stock fallbacks still
  working: the AP at 10.0.0.1, or a power-cycle back to a booting state.
- The stock imager running on stale settings because Freestar answered a write and never passed it on.
- Any crypto, key or session handling outside the front.
- Rebuilding destructive factory methods.

## Scope: the system, power, time and location methods, without the network group

The names come from `docs/validation/imager-request-surface.md`, groups "network, power and system" (69) and "time and location" (3).
That grouping is by name only and has not been checked against the handlers. Checking it is the plan's first task.

Each method gets exactly one of these dispositions:

| disposition | meaning | examples (to be confirmed by the classification) |
|---|---|---|
| **answer** | Freestar answers; the stock imager never sees it | `test_connection`, `pi_get_info`, `pi_get_time`, `get_disk_volume`, `get_power_supply`, `need_reboot` |
| **answer + write through** | stock first, then Freestar (rules below) | `set_app_setting`, `cali_user_location`, `set_merid_setting`, the system members of `set_setting` |
| **refuse** | a fixed error in the stock error shape, never rebuilt | `format_emmc`, `factory_test_control`, `get_factory_test_state`, `popen`, `trigger_test_crash`, `reset_factory_focal_pos`, `start_demonstrate`, `stop_demonstrate` |
| **stock** | stays relayed for now, with a reason recorded | the network group; `get_device_state` (it merges camera, mount and storage state the stock imager owns), `get_setting` if it reports imaging state Freestar does not hold, `start_func`/`stop_func`/`is_func_work` (they run imaging functions) |
| **front** | already answered by the front (the handshake) | `get_verify_str`, `verify_client`, `pi_is_verified` (see below) |

How the classification is decided: read each handler in the decompiled imager. As with all clean-room work, read it for names,
members and side effects only, and copy no code. For each method, record:

1. what it reads and writes, and whether the stock imager later reads that state for imaging, tracking or solving;
2. its reply shape, codes and error texts;
3. any event it emits.

The table goes in the repo. It is the contract the daemon is built and tested against.

## Write-through rules (my call, from the builder check)

- **Stock first.** The front sends the write to the stock imager and waits for its reply.
  - If stock rejects it, or doesn't answer within the stock timeout, the client gets stock's reply (or the stock timeout error)
    and Freestar applies nothing.
  - If stock accepts it, the front sends the write to `freestar-system`, and the client gets Freestar's reply.

  This is how the anti-goal about stale settings is kept: Freestar never claims a value the stock imager refused.
- **Members Freestar doesn't own go to stock whole.** `set_setting` and `reset_setting*` carry imaging, stacking, guest and master
  members (`guest_mode`, `master_cli`, `cli_*`) as well as system ones. Freestar takes a request only when every member in it is
  one the classification marks as Freestar's. Anything else, including any guest or master member, goes to stock unchanged, with
  stock's validation and error codes (210, 300 and so on).
- **The stock imager is the source of truth while it runs.** At every start, `freestar-system` reads its copy of every
  write-through value from the stock imager over loopback, before it reports ready. This covers writers that bypass the front: local
  loopback clients, the stock Bluetooth daemon if it runs, the imager's own changes, and stock state lost from its RAM layer at a
  restart. `system.json` keeps only the values Freestar alone owns.
- **If `freestar-system` is down**, the front routes every method to stock (as in stage 0). The writes still reach stock, and the
  next start re-reads them, so nothing drifts. The units are joined with `Wants=`, not `Requires=`, so the front never stops
  because the system daemon did.

## How it fits together

```
outside client ──4700──▶ (redirect) ──▶ freestar-front :4705
                                         │  crypto, admission, per-client session
                                         │  route by method:
                                         ├── "stock"   ──▶ stock imager 127.0.0.1:4700 (as today)
                                         ├── "answer"  ──▶ freestar-system 127.0.0.1:<port>
                                         ├── "answer + write through"
                                         │        ──▶ freestar-system (its reply goes to the client)
                                         │        ──▶ stock imager    (its reply is dropped)
                                         └── "refuse"  ──▶ freestar-system (fixed error)
```

- **The front.**
  - A routing table, loaded from config, maps a method name to a target. A method not in the table goes to stock.
  - Routing happens after decryption and after all of stage 0's checks, so nothing about admission or the plaintext rules changes.
  - Batches (JSON arrays) are routed per element only if all elements share one target. A mixed batch goes to stock in this stage, unless any element is a `refuse` method: then the front answers the whole batch itself (refuse elements with their refusal, the rest with 103 "method not found") and stock sees none of it (final-review ruling, 2026-12-10; `daemons/front/README.md`, Routing).
  - Replies still pass through the session state machine, so sealing and the plain-reply rules (R39) are unchanged.
  - The write-through copy is sent on the same per-client loopback connection to the stock imager, and its reply is matched by id
    and dropped. The front makes sure that ids it injects cannot collide with the client's own ids.
- **`freestar-system`.**
  - A Rust daemon in the guider's style: Type=notify, User=pi with only the extra rights a method needs (see below), Restart=always.
  - It listens on loopback only.
  - One connection per front client, or one shared connection with ids passed through. The builder picks; both are fine.
  - It never sees ciphertext or keys.
- **Stored state.**
  - Values Freestar owns live in `/home/pi/freestar/system.json`, written atomically. Examples: app settings, user location,
    meridian setting, Wi-Fi country.
  - The stock imager keeps its own copy because of the write-through.
  - On first start, Freestar reads its initial values once from the stock imager, through stock `get_*` calls on loopback, so the
    two agree from the start.
- **Rights (my call, from the builder check).** A separate root helper, `freestar-system-helper`, a socket-activated unit on a Unix
  socket that only `pi` can reach, runs a fixed list of verbs: reboot, shutdown and anything else the classification proves needs
  root. Each verb takes typed arguments, never a shell string. The system daemon itself has no root. Reboot and shutdown go through
  `systemctl`, so the guider, the stock world and the release-confirmation boot count are stopped and kept in the normal order. The
  helper reproduces whatever the stock handler does first (for example parking the arm), as the classification records. Time
  setting may already belong to `freestar-guider` (`pi_set_time` is a guider method); the classification confirms which daemon
  owns it.
- **Events.** For now, events stay with the stock imager. If a method Freestar takes over is one the stock imager would have
  followed with an event, and that event will no longer come, the classification records it, and Freestar emits the event in
  the stock shape. The front then merges it into the client's event stream (sealed as usual).
- **Switching a group back.** The routing table's config can send any method or group back to `stock`. The change takes effect when
  the front restarts. No new release is needed.

## Proving parity

- A host-side comparison harness, built on the same seestar_alp client code as Task 8, sends every non-destructive in-scope method to:
  - the stock imager directly, through loopback 4700 on the unit;
  - Freestar, through outside 4700.

  It then compares the reply shapes: members, order, types and codes. Values that legitimately differ, such as timestamps and free
  space, are compared by type, not by value. Results are recorded by method name and shape only, never by body.
- The harness's comparison is driven by the classification table, so a method cannot ship without a recorded match.
- Write-through methods are checked twice: Freestar's later `get_*` reflects the change, and the stock imager's `get_*` reflects it too.
- Failure tests on the unit:
  - stop `freestar-system` and confirm every method still answers through stock;
  - start it again and confirm it re-reads its values from stock;
  - a write stock rejects reaches the client as stock's error.

## Constraints carried over

- Clean room. No ZWO code or captures are committed. Decompiled output is read for names, counts and tables only.
- Never use the Seestar app. Freestar daemons run only under a Freestar boot.
- Never log request or reply bodies. Wi-Fi methods carry passwords.
- Commit straight to main. Every deferral goes in `docs/research/deferred.md`.

## Left to the builder

- The daemon's loopback port. It must not be one the stock software or Freestar uses (4030, 4040, 4350, 4361, 4400, 4700–4705,
  4720, 4800–4804).
- One connection or a shared one between the front and `freestar-system`.
- The format of the routing config, and where it lives: in `front.json`, or in its own file.
- The order the groups ship in. Suggested: time and info getters first, then settings with write-through, then power, then Wi-Fi.
- How a method the classification finds is really imaging state gets moved to **stock**, with the reason recorded.
