# Freestar front for port 4700 (imager stage 0): design

Owner decisions 2026-12-10: approach A (a session-terminating front); guest mode stubbed and deferred. Roadmap row: stage 0 in
`docs/research/imager-roadmap.md`. Deferred items are tracked in `docs/research/deferred.md`.

## Intent

Put a Freestar daemon between outside clients and ZWO's imager on the control port 4700, without changing what a client sees. The front
answers the session handshake and the `rpc1` encryption itself, then passes requests through to the stock imager on loopback. This is
the seam every later imager stage uses: a stage takes over a method group by answering those methods in the front instead of forwarding
them, until the stock imager has nothing left to do.

## What the evidence says (2026-12-10, on the unit, Freestar boot, stock imager firmware 10.03)

- An outside client on 4700 must verify (`get_verify_str`, `verify_client` signed with the compatibility key). Unverified, only
  `test_connection` is answered; other requests are ignored (`client_verified error`) and the connection is dropped after 15 s idle.
  OBSERVED.
- A successful `verify_client` returns `result.key_envelope` with `msg_fmt: "rpc1"`; after that every request except the plaintext list
  must be an `rpc1:` record, and a plaintext request closes the connection. OBSERVED, and spec `control/secure-communication.md` R29 to R41.
- A connection from `127.0.0.1` is treated as verified and needs no encryption: plain JSON `get_device_state`, `pi_get_time` and
  `get_view_state` were answered. OBSERVED. Spec `session-handshake/verification-and-roles.md` R31.
- The key envelope is wrapped with a public key fixed in the firmware; the client unwraps it with the matching private key (spec R13,
  R14). So the device side needs **only the public key**, which the guider bridge already loads (`public_key` in guider.json).
- The kernel has no nf_tables, but legacy iptables with the `nat` table and the `REDIRECT` target; the unit already carries a legacy NAT
  rule (hotspot masquerade). OBSERVED.
- The app never dials 4040 or 4030, and the guider ports are outside the `rpc1` gate (spec R33, `transport/ports.md` R1), so the guider
  bridge needs no change.

## Goals

1. An outside client (seestar_alp now, the app in principle) connects to 4700 as before, completes the handshake, runs `rpc1`, and
   every request, reply and event behaves as it did against the stock imager.
2. The stock imager keeps working unchanged behind the front; nothing in ZWO's files changes.
3. One switch to undo: stop the front service and the redirect goes with it.
4. A clear hook for later stages: a method table in the front, empty in stage 0, that answers locally instead of forwarding.

## Non-goals

- Guest mode, master claim and release, `Client` events and the 8-client cap (deferred; see Stubs).
- Port 4800 (image socket), 4701 and 4702; UDP 4720 discovery (already Freestar's).
- Answering any imager method itself in stage 0.
- The 9.75 Wi-Fi field encryption (`enc1`) inside requests (deferred; see Risks).

## Anti-goals (a failure even if it works)

- The private key on the unit, or any key, secret or session value in the repo or the logs.
- Logging request or reply bodies: they can carry Wi-Fi passwords. Log method names, ids, sizes and outcomes only.
- A redirect that outlives the front, so that 4700 is dead while the front is down.
- Testing with the Seestar app (it forces a firmware upgrade).

## Constraints

- Rust daemon in `daemons/front`, same layout, build (cross to armv7, `--locked`, cached registry fetch, no vendoring) and service style as
  the other daemons (Type=notify, `Restart=always`, unprivileged user `pi`).
- Crypto from RustCrypto crates (`rsa` with OAEP SHA-256 and PKCS#1 v1.5 SHA-1 verify, `hkdf`, `sha2`, `sha1`, `aes-gcm`, `base64`);
  randomness from the OS.
- Wire format is fixed by the spec (R9 to R16, R29 to R41) and must interoperate with seestar_alp's `device/rpc_crypto.py`.

## Approaches considered

- **A. Session-terminating front (chosen).** The front runs the handshake and `rpc1` with the client and a plain loopback connection to
  the stock imager per client. Can read and, later, answer every request.
- **B. Byte pass-through.** Ruled out: over loopback the stock imager treats the client as local and would not run the session the client
  expects, and the front could never read requests to take methods over.
- **C. Front as an encrypted client of the stock imager over the unit's own address, private key on the unit.** Ruled out: its only gain
  was keeping ZWO's guest mode, which the owner deferred; it puts a ZWO private key on the unit and all relayed clients would share one
  address (no MAC, cap counting unclear).

## The design in outline

**Placement.** `freestar-front` listens on TCP **4705** (all interfaces). An iptables-legacy rule in `nat PREROUTING` redirects TCP 4700
arriving on any interface other than `lo` to 4705. Loopback traffic is not in PREROUTING, so the front (and Freestar's own daemons) still
reach the stock imager on `127.0.0.1:4700`. The service adds the rule only after the daemon reports ready (`ExecStartPost=+...`, the `+` runs that hook as root while the daemon
itself runs as `pi`) and removes it
on any stop or failure (`ExecStopPost`), so the rule exists only while the front runs. A direct outside connection to 4705 is refused
by a filter rule, or simply accepted the same way (builder's call, see Open items).

**Per client connection.**

1. Accept, if fewer than 2 clients are connected; otherwise send the stock imager's `Alert` (`"Exceed the maximum number of
   connections"`) and close, as the stock imager does.
2. Open one loopback connection to `127.0.0.1:4700` for this client. Its lifetime is tied to the client's: either closing closes both.
3. **Unverified state.** Answer `get_verify_str` locally (32-character challenge, base64 of 24 random bytes; a new challenge resets any
   session on this connection, spec R10). Answer `verify_client {sign, data}` locally: check the challenge is the one issued, check the
   SHA1withRSA signature with the public key; on success generate the 48-byte material, wrap it with RSA-OAEP-SHA256 and the label
   `seestar-rpc-envelope-v1:<challenge>`, derive the per-direction keys (HKDF-SHA256 with the first 16 bytes of the material as salt and the session identifier,
   bytes 16 to 47 as input key material, info `seestar-rpc-v1/json/c2s` and `/s2c`, 20 bytes out: AES-128 key then 4-byte nonce prefix;
   spec R16, R30, R38), and reply
   with `key_envelope {version 1, wrap, kdf, cipher, msg_fmt "rpc1", data}`; on failure reply 207 (as the guider bridge does).
   Forward `test_connection` only; drop anything else and log it, as the stock imager does (`client_verified error`); close after 15 s
   idle. (Amended at the final review: the 15 s receive-idle close applies in every state, verified or not, and any received bytes
   renew it, per spec `session-handshake/liveness-and-ordering.md` R40, R41.)
4. **Armed state.** Each inbound line is either an `rpc1:` record (decrypt, check sequence and tag, forward the plaintext line upstream) or a
   plaintext request whose every method is on the spec R34 list (forward as is, remember its id so the reply goes back plain). Any other
   plaintext, a bad record, a replay or a size violation closes the connection (spec R35). Batches (a JSON array) are forwarded as one line.
5. **Upstream to client.** A line answering a remembered plaintext id goes back plain; every other line (replies, `PiStatus`, `Alert`,
   forwarded guider events) is encrypted as an `rpc1:` record, unless it passes the R34 method classifier (spec R39).
   (Amended at the final review: before verification, events, meaning objects with an `Event` member and no `id`, go back plain,
   since spec `events/envelope.md` R13 gives an admitted, unverified connection the broadcasts; the `Version` greeting is dropped,
   as it describes the front's loopback connection. Other replies are still dropped.)
6. The verify methods are never forwarded upstream; the loopback connection is already verified.

**Code layout.** A new crate `daemons/seestar-crypto` (library) holds: signature check (moved from the guider bridge, which then uses
it), the envelope wrap, the HKDF key schedule, and the `rpc1` record encode and decode with sequence tracking. `daemons/front` holds the
listener, per-client session state machine, the upstream relay, the local method table (empty), the config and the service glue.

**Config** `/home/pi/freestar/front.json` (or the guider's convention; builder matches it): `listen_port` (4705), `upstream`
(`127.0.0.1:4700`), `public_key` (absolute PEM path, the same file the guider uses), `max_clients` (2).

**Stubs (stage 0).** No guest table, no master: every verified client gets the full table. `set_setting` with `guest_mode`, `master_cli`,
`cli_name` or `cli_uuid` is forwarded unchanged; the stock imager accepts it but relayed clients are local to it, so it has no effect on
them. The front keeps a hard cap of 2 clients.

## Testing

- **Host unit tests** (Rust): known-answer tests for the key schedule and the record format; round trips; tamper, replay, wrong-label and
  size cases; the state machine against a fake upstream (plaintext list, close-on-violation, plain-reply tracking, cap, idle close).
- **Interop test** (Python, `tools/tests`): seestar_alp's `rpc_crypto.py` as an independent client against the host-built front and a fake
  upstream. Needs the compatibility private key, read from `~/dev/seestar_private_key.pem` when present and skipped otherwise; never
  committed. A throwaway test keypair covers the same paths in CI.
- **On the unit** (owner present; indoors, parked; no motion): with the front installed, seestar_alp as client: handshake, `get_device_state`,
  events arriving encrypted, scenery `iscope_start_view` and `iscope_stop_view`, a third client refused, `test_connection` heartbeats over a
  few minutes (the upstream must not idle out), then `systemctl stop freestar-front` and confirm direct 4700 works again and the rule is
  gone.

## Risks

- **Wi-Fi field encryption.** If a client sends a 9.75 `enc1:` field (for example `pi_set_ap` `params.key`) through the front, the stock
  imager cannot decrypt it on a loopback connection that has no session. Stage 0 forwards it unchanged and the request may fail; recorded
  as deferred.
- **Idle upstream.** The stock imager closes 4700 connections with no traffic after 15 s for outside clients; whether that applies to a
  local connection is unknown. Clients send `test_connection` heartbeats, which the front forwards, so this should not bite; the on-unit
  test checks it.
- **Event classification edge** (spec R39): a forwarded guider event carrying an allowlisted `method` would go plain on the stock imager;
  the front applies the same classifier so behaviour matches.

## What is left to the builder

0. Confirm on the unit that the stock imager sends its broadcasts (`PiStatus`, `Alert`, forwarded guider events) to a loopback client;
   the relay design assumes it does.

1. Whether to block direct outside access to 4705 or leave it equivalent to 4700.
2. The exact config path convention (match the guider's).
3. Known-answer vectors: derive them from seestar_alp's `rpc_crypto.py` with a fixed material and challenge, and record the derivation.

## Calls I made (the owner may overturn any)

- Port 4705 for the front.
- The redirect lives in the service's start and stop hooks, not in a separate unit, so it can never outlive the daemon.
- A shared crypto crate, with the guider bridge moved onto it.
- 2-client hard cap, mirroring the stock default with guest mode off.
- Unverified clients get exactly the stock behaviour (only `test_connection`, 15 s idle close).
