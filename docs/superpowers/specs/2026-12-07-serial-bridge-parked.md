# Serial bridge daemon (TCP 4030, 4040): parked until the guider is replaced

Status: parked by the owner 2026-12-07 ("one plus 3": defer the bridge, start the imager's 4801 file methods).
Nothing is built.

## Why it is parked

The mount serial line on the S50 is `/dev/ttyS3`. The stock guider (`zwoair_guider`, as `pi`) holds it open
all the time, and holds it **exclusively** (OBSERVED 2026-12-07, stock boot, read-only probes):

- as `pi`, `open("/dev/ttyS3")` fails with `EBUSY`;
- `sudo stty -F /dev/ttyS3 -a` works (root bypasses the exclusive lock) and shows 115200 baud.

The guider's mount driver uses that line for every slew and park, through the 4700 to 4400 relay, whether or not
anything uses 4030. The stock bridge shares the line only because it lives in the same process. A separate
daemon cannot take the line without `CAP_SYS_ADMIN`, and opening it first would break the mount. Taking the
listeners alone is possible (the port-carving probe, 2026-12-07, showed the guider carries on without 4030 and
4040) but is useless without the line. Nothing the owner uses dials 4030 or 4040; the app never does.

So the bridge belongs in the guider replacement, which will own the line itself.

## Decisions to keep (owner, 2026-12-07)

- **Admission is a setting.** `open` (default, no key check, like firmware 9.75 with `secure_communication`
  off) or `signed` (`get_verify_str` and `verify_client` on 4040 gate 4030 by source IP, as stock does).
  The signed mode reads a public key from a file path in the config; no ZWO key is shipped, so no clean-room
  exception is needed. The app never dials 4030 or 4040, so `open` cannot break it. With `open`, any LAN
  client can write to the mount's motor controller: say so in the README.
- **The device is data**, a table keyed on `/proc/device-tree/model`, like `models.json`. Only the S50 row
  (`/dev/ttyS3`) is known; no guessed rows for other models.
- Line settings: the guider opens the line at 115200 8N1 (`mount-serial-commands` R2), not the 9600 in the
  bridge chapter's R3. A bridge must not apply termios on open; only `set_settings` changes it.

## Gap to report to `seestar-spec`

`spec/guider/serial-bridge.md` R3 says several clients and the guider's own mount driver share the line. It
does not say the guider opens it exclusively, so a second process cannot open it. Also R3's 9600 default
differs from the observed 115200.
