# freestar-guider

Freestar's open replacement for the stock guider (`zwoair_guider`): the JSON server on **TCP 4400**, the mount driver
for `/dev/ttyS3`, and the serial bridge on **TCP 4030** (raw) and **TCP 4040** (control). Clean room: behaviour only
(bytes, texts, order, timing), never ZWO code.

Design: `docs/superpowers/specs/2026-12-08-guider-daemon-design.md`. Evidence: `docs/validation/guider-reference.md`
(OBSERVED on a stock boot), `guider-frame-source.md`, `guider-stock-world-without-guider.md`,
`guider-imager-requests.md`, `guider-gaps-for-seestar-spec.md`. Plans: `docs/superpowers/plans/2026-12-08-guider-daemon-*.md`.

## Status

Built, host-tested and **running on the unit** (Freestar boot; results in `docs/validation/guider-on-unit.md`): the 4400 protocol
and server, the mount driver, the getters, goto, park, sync, abort, `scope_move_left_by_angle`, `scope_fine_move`, the stock mount
start-up (time and site), and the serial bridge. The stock imager's dithered stack ran end to end on it (588 good frames over three
hours, no guider restarts). Note that the S50 imager's own dither is `scope_fine_move` plus `scope_sync`: it never sent `guide`,
`dither` or `loop` to the guider, so those are exercised only on the host. The guiding workflow (`src/guiding.rs`,
`src/methods_guiding.rs`) drives a **simulated guide star**, because the stock guider has no real frame input; its control laws
are approximations from behaviour. **Not built or not observed:** real guide pulses to the mount (the serial form is unobserved),
`:SZ#`, and the stock `-H` go-home.

## What it answers on 4400

`test_connection`, `get_connected`, `get_app_state`, `get_setting`, `set_setting`, `speed_move_ratio`, `scan_am5`
(answers 210), `get_mount_list`, `can_goto`, `get_pixel_scale`, `scope_get_cap`, and the mount getters
`scope_get_equ_coord` (which also sends the `ScopeTrack` event, as stock does), `scope_get_state`, `scope_get_horiz_coord`,
`scope_is_moving`, `scope_get_mode`, `scope_get_track_state`, `scope_get_pierside`, `scope_get_track_mode`,
`scope_get_slew_rate`, and the setters observed in capture B: `scope_abort_slew`, `scope_move`, `scope_set_track_state`,
`scope_park` (with its `ScopeHome` events), `scope_goto` (with `ScopeGoto`/`ScopeTrack` events; no `:SZ#`, which was not observed),
`scope_set_eq_mode`, `scope_set_location`, `scope_get_location`, `scope_get_time`, `scope_set_time`, `scope_sync`,
`scope_set_track_mode`, `scope_set_slew_rate`, and the beep and guide-rate answers (207 and 210), and `scope_speed_move` for the one case observed (percent at level 1, angle 0,
the rest answers 210 rather than a guessed rate). Anything else is `103 method not found`, which is also what the stock
32-bit guider says for `flip_calibration` and `get_device_state`. Reply lines are byte-compatible with the stock ones
(member order, `\r\n`); the imager checks some replies by substring.

The mount is touched only when a request needs it; nothing polls the line at rest. While a motion runs, the goto and park watcher reads the status every 500 ms until it ends, the move-by-angle worker reads the axis angle (`:GDr#`), and a fine move waits for the stop (as stock does). With no mount (the device is absent or
held by another process) a mount request answers 315.

## The serial bridge

4030 passes raw bytes between clients and the mount line; 4040 takes `set_settings` and `disconnect`. **With the default
`admission: "open"`, any client on the network can write to the mount's motor controller.**

`"admission": "signed"` gates 4030 by source address, as stock does. A client first completes the handshake on 4040:
`get_verify_str` returns a random 32-character challenge (`{"str": ...}`), then `verify_client` with `{"sign", "data"}`, where
`data` is that challenge and `sign` is its base64 SHA1withRSA signature. The signature is checked against the RSA public key
in the PEM file named by `public_key` in `guider.json` (`BEGIN PUBLIC KEY` or `BEGIN RSA PUBLIC KEY`; the key is the owner's
to provide, none is shipped). On success the reply is `0` (firmware 9.31 style; the 9.75 encrypted-RPC envelope is not built).
A 4030 client is accepted only while a verified 4040 client from the same address is connected, and is dropped when the last
one goes. A challenge is good for one attempt, a failed attempt clears verification, and without a usable key nobody verifies
(fails closed). Under `open` the two handshake methods answer 103.

`set_settings` stores the settings and answers 0, as stock does, but a changed baud rate is not applied: the daemon sets
the line to 115200 8N1 raw every time it opens `/dev/ttyS3` (the kernel leaves it at 9600 cooked, and nothing else sets it
without ZWO's guider), and a warning is logged once if a client asks for anything else.

## Configuration

**Start-up.** Like the stock guider, `freestar-guider` configures the mount by itself once it answers: `:GV#` until it
does, `:GP#`, `:GVT#`, `:SH0#`, then the time (local time and the zone offset from the system clock) and, if `guider.json`
has a `"site": {"lat": <deg>, "lon": <deg east>}`, the site. A mount that has not had these answers `:GAT#` with `e7#` and
refuses a goto (found on the unit, 2026-12-08). It retries every 10 s while the mount does not answer. The site lives in the
unit's file only.

`/home/pi/freestar/guider.json` (all members optional): `device` (default `/dev/ttyS3`), `mount_name` (default
`Seestar S50`), `admission` (`open` or `signed`), `public_key` (absolute path of the PEM a `signed` bridge checks against), `site` (`{"lat":..,"lon":..}`, see Start-up), `trace` (`true` logs each 4400 request as `method -> code` to the journal, never parameters). Arguments: `--listen`, `--control`, `--bridge`, `--config`.

## Build and test

`cargo test` (dependencies come from crates.io, pinned by `Cargo.lock`; the pinned toolchain is in `rust-toolchain.toml`). The black-box
test runs the real binary and fuzzes all three listeners, failing on any thread panic. The release profile uses
`panic = "abort"`.
