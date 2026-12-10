# Deferred work

A running list of things decided "not now". Each entry says what was deferred, when, why, and where it would be picked up. Remove an
entry only when the work is done, and say where it went.

| item | deferred | why | picked up in |
|---|---|---|---|
| Guest mode: the 8-client cap, the five-method guest table, `set_setting guest_mode` taking effect, closing guests when it goes off | 2026-12-10 (owner) | relayed clients are local to the stock imager, so its guest mode cannot apply behind the front; the owner does not need it yet | a front stage that owns `set_setting` and the client table; behaviour in `docs/validation/imager-request-surface.md` (Guest table, Guest mode) |
| Master claim and release (`master_cli`), client identity (`cli_name`, `cli_uuid`), `Client` events, MAC-based master restore | 2026-12-10 (owner) | same as guest mode | same as guest mode |
| Front for port 4800 (main camera image socket) | 2026-12-10 | plaintext and outside the encryption gate; clients reach it directly | imager stage 3 or 4 (camera, imaging) |
| Freestar guider sending local requests (for example `play_sound`) to 4701 as the stock guider does | 2026-12-09 | found while reading the ports; not needed for anything tested so far | when guider sounds are wanted |
| Star-mode camera trace; plate solver on single live frames | 2026-12-10 | need a clear night | `docs/validation/night-tests.md` |
| Sending spec corrections upstream (main table 275 vs 264/269, 4701 `play_sound`, magnetometer thread exits on `EINTR`) | 2026-12-10 | not blocking | any time |
| Hardening the front's slots against a slow-drip peer (1 byte every <15 s holds one of the 2 slots, as with the stock imager under R40) | 2026-12-10 | matches stock behaviour; only a hostile LAN peer gains anything | a front hardening pass (for example a per-line completion deadline) |
| A synthesized `Version` greeting for outside clients (the front drops the imager's loopback greeting, which reports the internal view) | 2026-12-10 | R5: clients must not wait for it; seestar_alp reads the version from `get_device_state` | when a client is found that displays the greeting |
| Front minor findings from the build review (`RecordError::Size` doubling, no zeroize, unasserted `ToUpstream` from the upstream reader, unthrottled refusal log, lossy UTF-8, no blocked-upstream-write test, and others) | 2026-12-10 | none affects a client; listed in the review ledger | a front tidy-up pass |
| The network group (`pi_station_*`, `pi_set_ap`, `pi_get_ap*`, `pi_set_5g`, `set_wifi_country`, `check_internet`, `remote_*`, `pi_encrypt`) and `enc1:` field decryption in the front | 2026-12-10 (owner) | the stock world still runs Wi-Fi (`wpa_supplicant`, `network.sh`, hostapd); a partial takeover means two controllers or getters that disagree with setters | its own stage after stage 1: replace the stock network scripts as one piece, owner present for every change |
