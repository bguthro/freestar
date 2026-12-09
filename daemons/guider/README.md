# freestar-guider

Freestar's open replacement for the stock guider (`zwoair_guider`): the JSON server on **TCP 4400**, the mount driver
for `/dev/ttyS3`, and the serial bridge on **TCP 4030** (raw) and **TCP 4040** (control). Clean room: behaviour only
(bytes, texts, order, timing), never ZWO code.

Design: `docs/superpowers/specs/2026-12-08-guider-daemon-design.md`. Evidence: `docs/validation/guider-reference.md`
(OBSERVED on a stock boot), `guider-frame-source.md`, `guider-stock-world-without-guider.md`,
`guider-imager-requests.md`, `guider-gaps-for-seestar-spec.md`. Plans: `docs/superpowers/plans/2026-12-08-guider-daemon-*.md`.

## Status (plan 2 of 4)

Built and host-tested: the 4400 protocol and server, the mount driver (against a scripted fake mount), the getters and
`scope_abort_slew`, the imager's non-guiding requests, and the serial bridge. The guiding workflow (plan 3) is built against a **simulated guide star**: the stock guider has no real frame input, so
`loop`, `find_star`, `guide`, `dither`, `stop_capture`, calibration, the paused state, the algorithm parameters (names, ranges and the
R34a substitutes) and the settle state machine drive a deterministic model star that responds to the pulses the engine sends
(`src/guiding.rs`, `src/methods_guiding.rs`). The guide algorithms' control laws are approximations from behaviour. **Not built:**
the 4500 image server, real guide pulses to the mount (the serial form is unobserved), a successful `scope_sync` and `dither`
on a real star (never observed), the image/unit wiring and the on-unit proof (plan 4). It has never run on the unit.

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

The mount is touched only when a request needs it; nothing polls the line except the park watcher, which reads the status every 500 ms until the mount is home (as stock does). With no mount (the device is absent or
held by another process) a mount request answers 315.

## The serial bridge

4030 passes raw bytes between clients and the mount line; 4040 takes `set_settings` and `disconnect`. **With the default
`admission: "open"`, any client on the network can write to the mount's motor controller.** `"signed"` is not built and
fails closed (no 4030 client is accepted). `set_settings` stores the settings and answers 0, as stock does, but a changed baud rate is not applied: the daemon sets
the line to 115200 8N1 raw every time it opens `/dev/ttyS3` (the kernel leaves it at 9600 cooked, and nothing else sets it
without ZWO's guider), and a warning is logged once if a client asks for anything else.

## Configuration

**Start-up.** Like the stock guider, `freestar-guider` configures the mount by itself once it answers: `:GV#` until it
does, `:GP#`, `:GVT#`, `:SH0#`, then the time (local time and the zone offset from the system clock) and, if `guider.json`
has a `"site": {"lat": <deg>, "lon": <deg east>}`, the site. A mount that has not had these answers `:GAT#` with `e7#` and
refuses a goto (found on the unit, 2026-12-08). It retries every 10 s while the mount does not answer. The site lives in the
unit's file only.

`/home/pi/freestar/guider.json` (all members optional): `device` (default `/dev/ttyS3`), `mount_name` (default
`Seestar S50`), `admission` (`open` or `signed`), `site` (`{"lat":..,"lon":..}`, see Start-up), `trace` (`true` logs each 4400 request as `method -> code` to the journal, never parameters). Arguments: `--listen`, `--control`, `--bridge`, `--config`.

## Build and test

`cargo test --offline` (all dependencies are vendored; the pinned toolchain is in `rust-toolchain.toml`). The black-box
test runs the real binary and fuzzes all three listeners, failing on any thread panic. The release profile uses
`panic = "abort"`.
