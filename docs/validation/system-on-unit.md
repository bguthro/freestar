# freestar-system on the unit (OBSERVED 2026-12-10)

Plan: `docs/superpowers/plans/2026-12-10-system-methods.md`, Task 9. Design: `docs/superpowers/specs/2026-12-10-system-methods-design.md`.
Classification: `docs/validation/system-classification.md`.

Conditions:
- The owner was present. The scope was indoors, parked and charging, with no slews.
- The client side was the parity harness (`tools/research/system_parity.py`), plus small one-off scripts built on it. All of them ran from the Mac, using seestar_alp's `rpc_crypto.py` and the compatibility key.
- Stock was reached on its loopback 4700 through an SSH tunnel.
- Only shapes, codes, lengths and equality were recorded: no request or reply bodies, and no setting values.

## Releases

Three releases were installed in turn, each built with `out/p3i/zImage`. That zImage was first found byte for byte inside the saved
boot image of the confirmed `-177` release. Each release confirmed itself.

| Release | Found | Fix |
|---|---|---|
| `0.3.1-200-g00df748` | `freestar-system` never sent READY. Its seed request ids started at 4 706 000 000, and the stock imager echoes ids modulo 2^32: 4706000123 came back as 411032827, while 2147483000 and 47060 came back unchanged. The seed never matched its reply. The front fell back to stock for everything, as designed. | ids now start at 470 600 000 and stay in `1..=i32::MAX` (`240f46a`) |
| `0.3.1-202-g240f46a` | Seeded about 16 s after boot (5 attempts while stock started), and the system reached `running`. Parity: 4 of 5 matched. `pi_get_time` `time_zone` was 17 characters against stock's 16, equal after stripping: stock strips the file's trailing newline. | strip the trailing line end (`e32ea0a`) |
| `0.3.1-203-ge32ea0a` | All checks below. | |

## Results (`0.3.1-203` unless noted)

| Check | Result |
|---|---|
| Start-up | `freestar-system` and `freestar-front` active, NRestarts 0 for both. Seeded after 5 attempts. `systemctl is-system-running` reached `running`. `/usr/share/freestar/system-classification.json` installed. |
| Seed assumption | `lang` and `beep_volume` are top-level members of stock's `get_setting` result. |
| Parity, preconditions | `freestar-system` active, `front.json` without `to_stock`, a fresh connection, no app connected. During the run the front held a connection to 127.0.0.1:4706, so Freestar answered. |
| Parity | `test_connection`, `test`, `pi_get_time`, `need_reboot`, `get_power_supply`: all match by value (code, error text, result values; `pi_get_time` hour, min and sec by type). |
| Write-through (`-202`) | `set_setting` of `lang`, then of `beep_volume`, each to its current value. Through Freestar and from stock directly, the reply is the same shape and code (0, integer result). `/home/pi/freestar/system.json` is mode 0600 and holds exactly those two members, equal to stock's values. It is first written on the first `set_setting`, not by the seed. |
| Write rejected by stock (`-202`) | `lang` sent as a number: the client got stock's own error (109 `unexpected param`). Stock's value and `system.json` were both unchanged. |
| Refusal (`-202`) | `get_factory_test_state` through 4700: 210 `not supported`, no result. `popen` and `format_emmc` were never sent. |
| Stock batches (`-202`) | A two-element array of `test_connection` on stock's loopback got a two-element array reply. Stock does execute batches, so the front's rule that a batch containing a `refuse` method never reaches stock closes a real path. |
| `freestar-system` stopped (`-202`) | All 5 probes answered; the `time_zone` newline showed stock answered `pi_get_time`. |
| `systemctl start --no-block` (`-202`) | It seeded at once. A fresh client reached the daemon again, shown by the `time_zone` newline. |
| `to_stock: ["group:time"]` (`-202`) | `pi_get_time` answered by stock. `front.json` restored. |
| `mask` as rollback | Fails: `/etc/systemd/system/freestar-system.service` is the unit file itself. The root is an overlay whose upper layer belongs to the release, so `/etc` changes survive a reboot but not a release install. The READMEs were corrected. |
| Rollback by `to_stock` (`["group:info", "group:time", "group:settings"]`) across a reboot | The release stayed confirmed and the system reached `running`. All 5 probes answered, with no connection from the front to 4706. `front.json` restored and the front restarted; a fresh client reached the daemon again. |

## Not done here

- Power (`pi_reboot`, `pi_shutdown`) stays with stock. Stage 1's root helper was dropped (`docs/research/deferred.md`).
- Guest and master mode are deferred, as in stage 0.
- No night test was needed: nothing in stage 1 touches the camera, the mount or the guider.
