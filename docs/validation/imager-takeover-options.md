# Taking the imager over in stages

Nothing here was run on the unit. READ: `zwoair_daemon.sh` (firmware v3.5.0) and strings of `zwoair_imager`; OBSERVED: the unit's services
and listeners (2026-12-09, Freestar boot).

## Question

Can Freestar replace the imager one group of methods at a time while the stock imager keeps running for the rest, and if so how, given
that the app expects the imager on TCP 4700 (and 4800, 4701)?

## How the stock world starts and restarts the imager

READ. `zwoair_daemon.sh` is a loop that every 2 seconds checks the guider and the imager with `pgrep` and starts whichever is missing; it
tracks two imager processes (one started with an extra argument containing `a`, treated as a "slave"), and on restart kills any leftover
`solve-field` (astrometry.net's solver command), which is a second sign the solver is astrometry.net. OBSERVED: on a Freestar boot the unit
runs `freestar-stock-world.service` (ZWO's daemons in the stock world) and `freestar-camera.service` (the camera modules, loaded at boot).
So the supervisor, not systemd, owns the imager's life; killing the imager makes the loop restart it within seconds.

## Who talks to 4700, 4701 and 4800 and how they find it

OBSERVED listeners: 4700, 4701 and 4800 belong to `zwoair_imager` on 0.0.0.0. READ (spec, `transport/ports.md`): the app finds the unit by
UDP discovery (Freestar's discovery daemon answers) and then connects to 4700 for control and events, and to 4800 for the main camera's images (4801 files). Freestar's own daemons also
talk to the imager only through those ports. INFERRED: the app and the Android/iOS clients never use another port.

## What the stock imager does if its ports or helpers differ

INFERRED. No `4700`/`4800` port strings or a `--port` option were found in the binary, so the ports are probably compiled in and cannot be
moved. Loopback clients count as already verified in the stock secure-communication scheme (`control/secure-communication.md` R8), so a
relay on 127.0.0.1 would give every relayed client the trust of a local one: the relay must do its own admission check. A relayed client
appears to the imager as one loopback client, which can change per-client behaviour (client counts, per-connection events); unproven.

## Options

- **(a) Front and relay.** Freestar listens for the outside on 4700/4800 and relays to the stock imager on loopback, answering the methods it
  owns and forwarding the rest. Because the stock imager still binds 0.0.0.0:4700, the front takes outside traffic with an nftables
  redirect (outside 4700 to the front's port) and reaches the stock imager over loopback, which the rule does not touch. Rollback is
  deleting the rule. Cost: one front daemon plus the redirect; behaviour of relayed methods is unchanged; the front can start as a pure
  pass-through, so the proof step is cheap.
- **(b) Replace subsystems behind the stock method table.** Needs hooks inside ZWO's binary; not possible without patching it. Rejected.
- **(c) Full replacement, no stock imager.** Needs every group, the camera path and the ISP at once. Highest risk and no early value.
- **(d) Split by function.** Image I/O (4801, done) is already this. Frames on 4800 could be relayed with Freestar additions (events ride on 4700). Complements (a).

## Recommendation

(a), staged: first a pure pass-through front with the redirect and its own admission check (stage 0, no behaviour change, proves the
approach and the client-count question); then move method groups from the stock imager to Freestar in the order of
`docs/validation/imager-request-surface.md` (network, power, time and object lists first, then solving from stored frames, then camera,
stacking and focus last). The stock imager stays until the last group moves.

## Proof on the unit

Not run. Steps for a session with the owner: (1) with the scope indoors and parked, start a toy front on a spare port that relays to
127.0.0.1:4700 and check `test_connection` and one getter through it; (2) add an nftables rule redirecting a test source's 4700 to the
front, check the same requests, then `nft delete rule`; confirm 4700 works directly again; (3) connect a second client and compare
`tcp_client_num` and events with and without the front; (4) reboot-safety: the rule is not persisted until it is a unit. Stop at any
sign the stock imager restarts (the supervisor would), and do not use the Seestar app.

## Evidence

READ: `zwoair_daemon.sh`, imager strings, spec `transport/ports.md` and `control/secure-communication.md`. OBSERVED: services, listeners.
No packet or process test.

## Still unknown

Whether the imager's behaviour changes with all clients appearing on loopback; whether nftables is available in Freestar's kernel and image
(not checked); the "slave" imager process and what starts it; how the app handles a unit whose answer to some methods comes from a
different implementation (response-shape fidelity is the main risk); whether 4701 is needed by anything.
