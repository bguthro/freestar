# freestar-front on the unit (OBSERVED 2026-12-10)

Plan: `docs/superpowers/plans/2026-12-10-front-daemon.md`, Task 8. Design: `docs/superpowers/specs/2026-12-10-front-daemon-design.md`.
Owner present; scope indoors, parked, charging; no slews. Release `0.3.1-177-g79315e3`, which confirmed itself (`pending: no`,
`tries: 0`). The client side is seestar_alp's own `rpc_crypto.py`, driven from the Mac with the compatibility key; the unit holds
only the public half. Shapes and codes only: no request or reply bodies are recorded.

## Install, and a packaging mistake

The first package was built with the wrong kernel: `out/p2i/zImage`, an early development kernel, instead of `out/p3i/zImage`
(the one in `os/README.md`, and the one the last good release `0.3.1-125` carried; checked by finding each zImage in that
release's saved boot image). The installer builds the boot image from the unit's own p3 with the package's kernel in it. So p3
got the old kernel, whose initramfs predates the release layout: the unit booted through to stock (Raspbian, stock root, our old
kernel `#14`), wrote no `boot.log` line and did not count the boot, so the automatic rollback could not happen. Freestar's state
was intact (`current` `-177`, `previous` `-125`, both roots and boot images saved).

Recovery, with the owner's approval: the saved `-125` boot image (matching its `.sha256`) was written to `mmcblk0p3` (checked
`PARTNAME=boot`) and read back identical; one reboot then started `-177` on the right kernel (`#15`, Debian 13) as try 1, and it
confirmed. The saved `-177` boot image was then replaced with the same image, so a later rollback cannot bring the old kernel back.
Lesson: package with `out/p3i/zImage`, and check the zImage before uploading.

## Results

| Check | Result |
|---|---|
| Image contents | `/usr/lib/freestar/freestar-front` (0755), `front-redirect.sh` (0755), the unit and its `multi-user.target.wants` link |
| Before `front.json` exists | unit skipped (`ConditionPathExists`), no redirect rule, 4700 direct |
| Loopback client gets broadcasts (design item 0) | yes: a plain client on `127.0.0.1:4700` got `PiStatus` (first at 39 s, 3 in 180 s); 18 of 18 heartbeats answered |
| Start with `front.json` (`public_key` = `bridge-public.pem`) | active; listening on 4705; one `PREROUTING ! -i lo ... --dport 4700 REDIRECT --to-ports 4705` rule (none before) |
| Handshake through outside 4700 | `get_verify_str`, `verify_client` code 0, `key_envelope` unwrapped by seestar_alp |
| Encrypted request | `get_device_state`: sealed reply, code 0 |
| Scenery view | `iscope_start_view` (scenery) and `iscope_stop_view`: sealed, code 0; events `View`, `RTSP`, `WheelMove`, `ScopeTrack`, `PiStatus` all arrived sealed |
| Heartbeats | 98 `test_connection` over 302 s, none lost, slowest 0.18 s |
| Third client | `{"Event":"Alert", code 429, Msg "Exceed the maximum number of connections"}`, then a clean close, although it had sent a request first |
| Silent verified client | closed after 15.2 s (`idle: no bytes received`) |
| Log | peers, ports and close reasons only; no line matched method, params, result, `rpc1:`, ssid, password or `key_envelope` |
| `systemctl stop` | 0 redirect rules; a direct client (handshake, encrypted `get_device_state`) works against the stock imager |
| `systemctl start` | rule back (1) |
| `systemctl kill -s KILL` | restarted by systemd (`NRestarts=1`), exactly 1 rule, clients work through it again |

## Not checked here

- Wi-Fi methods through the front (`pi_set_ap`, `pi_station_set`) and the `enc1:` field path: deferred (`docs/research/deferred.md`).
- The Seestar app: never used (it forces a firmware upgrade). Whether it opens more than one 4700 socket is unknown; the front
  counts sockets, so a second one would be refused.
- A client that leaves without closing, in practice (covered by the 15 s close above).
