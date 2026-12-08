# Guider daemon (TCP 4400, 4500, 4040, 4030): design

Status: DRAFT for the owner's approval, 2026-12-08. Nothing is built. This is the design the spec and the plan
argue from; it is not the protocol spec (that is `seestar-spec/spec/guider/`, `/Users/bguthro/dev/seestar-spec`).

## Intent

Freestar shrinks the stock world one ZWO process at a time with clean-room Rust daemons. The guider
(`zwoair_guider -H`, run as `pi`) is next. It owns the mount serial line, which blocks the parked serial bridge
([2026-12-07-serial-bridge-parked.md](2026-12-07-serial-bridge-parked.md)), and it is the process everything
else leans on for the mount. Replacing it puts the mount under open code and lets the bridge exist.

The owner decided (2026-12-08): **full v1**. The first release includes dithering, so it includes the guiding
workflow, not only the mount.

## What the evidence says is used (OBSERVED in the binaries, 2026-12-08)

All from the unit's own `zwoair_imager` (sha256 `00134ab9...`, identical to firmware v3.5.0 armhf), the
`zwoair_guider` of the same package, and Android app 3.4.1 (3.3.2 gives the same answer). Method: string tables.
The catalog has 93 guider methods. Calibration of the method on the other groups: 236 of 285 imager methods,
13 of 15 file methods, 7 of 8 updater methods appear in the app, so an absent name is real evidence.

- The stock **imager** hard-codes JSON request templates to the guider: 34 catalogued methods, plus `get_app_state`,
  `get_setting` (`dither_raonly`, `guide_log_name`), `set_setting` (`dither_raonly`) and `test_connection`, which
  the 93-method catalog does not list. The dithering path is `loop`, `find_star`, `guide`, `dither`,
  `stop_capture`, `flip_calibration`, `get_flip_calibration`; the imager also has its own `StartDither`,
  `DoDither`, `dither_settling` and sends `speed_move_ratio` on every connect.
- The **app** sends 17 of the 41 `scope_*` methods, plus `pi_set_time`, `get_user_location`, `set_user_location`,
  `shutdown`; no calibration, algorithm or history method. `loop`, `guide`, `dither` match only as plain words.
- Together, **51 of 93** are referenced by the app or the imager; **42 are not** (calibration and algorithm
  getters and setters, history, mount-list selection, `guide_pulse`, exposure, binning and search-region
  setters, `scope_*_connection_*`, `scope_*_guide_rate`, `set_paused`, `set_lock_position`, and similar).
- ALP's real code uses 15 of 93, none of them guiding.
- The guider is **built from PHD2** (`WorkerThread`, `MyDev`, `usImage`, `GuideCamera`, `GuiderOneStar`,
  `GuidingLog`, PHD2's `.cpp` names in its error strings). It links no ZWO camera library: its camera classes are
  `ScopeOnCamera` and `CameraSimulator`, and it uses `memfd_create`. Frames therefore come from the imager by a
  route not yet established (see Open items).

## Goals

1. A Rust daemon, `freestar-guider`, that replaces `zwoair_guider` completely: the same four listeners, the same
   wire behaviour for every method the app or the stock imager sends, so neither can tell the difference.
2. Dithering works: `loop`, `find_star`, `guide` (calibrate, guide, settle), `dither`, `stop_capture` and their
   events, as the stock imager drives them.
3. It owns `/dev/ttyS3` (115200 8N1), including the mount command set, goto/park watcher, status flags, version
   gates; and the serial bridge (4030 raw, 4040 control) with the parked decisions kept (admission `open` or
   `signed`, device table keyed on `/proc/device-tree/model`, no termios on open).
4. Verified: host tests with a fake mount and a fake imager, then on-unit tasks with the owner, under a Freestar
   boot only (the stock world never runs Freestar daemons).
5. Every claim the daemon relies on is labelled OBSERVED, READ or INFERRED in the spec, and gaps are reported to
   `seestar-spec`.

## Non-goals

- The 42 unreferenced methods are not built to the stock behaviour in v1. Each is specified, and v1 answers it
  with a documented, deliberate reply (the spec says which: a faithful getter where it is cheap, `210 not
  supported` otherwise). Revisit if something is found to use one.
- No PHD2 user interface, no INDI, no ST4 output, no AO, no dark library beyond what `guide` needs (the stock
  `get_dark_info` and the dark methods are among the 42).
- No second client protocol, no new features, no model other than the S50 family (`isModelS50`, `S50N`, `S50P`,
  `S50V2` exist in the stock guider; only the S50 row of the device table is known).
- Not the imager (4700, 4701, 4800).

## Anti-goals (a failure even if it works)

- Anything that can drive the mount where the stock guider would not (a bridge in `open` mode lets any LAN
  client write to the motor controller: the README says so).
- Silently diverging from stock where the app or the imager can see it. A guess is labelled INFERRED and tested
  against the stock guider on a stock boot before it is relied on.
- Copying ZWO code. ZWO will not release source and we do not ask; binary-only behaviour goes through a clean-room
  spec. The guiding algorithms are PHD2's, which is open source: implement from PHD2's published behaviour and
  source, not from the guider binary, and check PHD2's licence against GPL-3.0-or-later before any code is reused
  (believed BSD-3-Clause; **verify**, do not assume).

## Constraints

- Rust, same layout as the other daemons: vendored dependencies, `--locked --offline` armhf cross-build in
  `os/build.sh`, no outside crates beyond what the other daemons already vendor unless justified.
- The unit has about 1750 MB of RAM and ZWO's stock imager shares it; the daemon must be small and bounded
  (frame buffers capped, connection cap, idle close as the stock guider does).
- The guider holds `/dev/ttyS3` exclusively; a separate process cannot open it while the stock guider runs. The
  stock guider therefore must not run when `freestar-guider` does (see Open items).
- Reverse-engineering observations on the unit are read-only unless the owner says otherwise. Do not use the
  Seestar app as a test: opening it upgrades a stock S50.
- Use `freestar-*` naming and the existing release flow (`freestar-release`, `freestar-upload`).

## Approaches considered

1. **One Rust daemon, guiding reimplemented from PHD2's public behaviour (chosen).** One process, one language,
   testable on the host with a fake camera feed and a fake mount. Costs the most code (star detection,
   calibration, guide algorithms, settle logic).
2. **Embed PHD2 as a library.** Least new algorithm code, but a large C++/wxWidgets-era codebase to cross-build
   for armhf with no network, a licence check on the whole tree, a memory cost on a 1750 MB unit, and an FFI
   seam in the middle of the safety-relevant path. Rejected unless approach 1 proves too costly.
3. **Phase it (mount, settings and bridge first; dithering later).** Faster to ship, but the stock imager sends
   `guide` and `dither` and would fail. Rejected by the owner: full v1.

Also rejected: running the stock guider beside ours (it holds the serial line), and merging with the imager
daemon (delays the work for no gain).

## The design in outline

One crate, `daemons/guider` (`freestar-guider`), library plus thin `main`, in the same shape as
`daemons/image-filer`: `protocol` (framing, 80-byte headers, error texts), `server` (listeners, connection cap,
idle rules), `methods` (dispatch table keyed on the catalog), `mount` (serial driver and command set behind a
trait so tests use a fake), `guiding` (looping, star selection, calibration, guide algorithms, dither, settle
state machine), `events` (the 33 events), `bridge` (4030/4040), `config` (JSON file, like the other daemons).
`daemons/sdnotify` is reused for `READY=1`.

**Spec first.** The work starts with a Freestar-side spec set (`daemons/guider/spec/`, the way the other daemons
carry theirs) and a reference document of the exact bytes and texts, built from `seestar-spec` plus new
observations. Gaps found go to `seestar-spec`.

**Evidence plan.** Today every guider claim is READ (static analysis); nothing was ever sent to a device. The
plan adds OBSERVED evidence under a stock boot, read-only: trace the stock guider's reads and writes on
`/dev/ttyS3` and its 4400/4500 loopback traffic while the stock world idles and while the owner does something
they choose (park, goto). Tool availability on the unit (`strace`, `tcpdump`) is unknown. Each observation that
needs the owner is listed in the plan and waits for their go.

**Verification.** Host: a pty-backed fake mount that speaks the `:cmd#` protocol, a fake imager client replaying
the imager's 61 hard-coded request names (with their templates), a replay of recorded guide frames (from the imager's frame path) through the
guiding code, a black-box test against the real binary like the other daemons, and a fuzz test that counts panics
in every thread (release builds use `panic = "abort"`). On the unit: Freestar boot, `freestar-guider` replaces
the stock guider, then the owner-approved tasks (read-only getters, then goto/park, then a dither run).

## Decisions kept from earlier (owner, 2026-12-07)

Admission is a setting (`open` default, or `signed`); the device is data, keyed on the model; no termios on open;
only `set_settings` changes the line. The bridge belongs in this daemon.

## What is left to the builder (open items to resolve in the spec phase, in this order)

1. **Frame source.** How the imager hands guide frames to the guider (`memfd_create`, a local socket, a file in
   `/tmp/zwo/`?). Determines whether the guider can be replaced without touching the imager, and what a host
   replay needs. Static analysis of both binaries, then an observation.
2. **How to run the stock world without the stock guider.** `zwoair_daemon.sh` starts and may restart it. Options:
   a Freestar-boot override that omits it; a bind-mounted stub. The mechanism, and what the stock imager does when
   4400 answers from a different process, must be shown on the unit.
3. **The four uncatalogued methods** (`get_app_state`, `get_setting`, `set_setting`, `test_connection`) and what
   the stock guider answers; also `get_fov`, `get_device_state` and `scan_am5` as seen in the imager's templates.
4. **The guiding algorithms' exact parameters and the PHD2 licence check** (item above).
5. **Events the imager consumes** (`MoveByAngle`, `GuideStarLostTooMuch`, `MountConnection`, `AutoOpenCamera`,
   `AppStateChange`, `MountMode`): exact shapes and timing.
6. **`flip_calibration`**: the imager sends it, but the name is not among the 32-bit guider's strings; check
   the 64-bit build and the dispatcher.
7. The S50 Pro startup motor-current check (the unit's model decides whether it runs), the `:GP#` firmware 9.75
   delta, and the version gates: carry over from `mount-serial-commands.md`.
8. Whether `speed_move_ratio`'s `pix_scale` and `cam_id` imply a wide-camera mode the daemon must keep.

## Calls I made (the owner may overturn any)

- "Full v1" means the guiding workflow the imager and app use (dithering), not all 93 methods; the other 42 are
  specified and answered deliberately.
- The daemon follows the image-filer's layout and verification style, and the same release flow.
- Guiding is reimplemented from PHD2's public behaviour, not embedded and not taken from the guider binary.
- The 4400/4040 client-auth step follows the stock behaviour for non-local clients; the stock imager's local
  connection is treated as verified, as stock does.
- Observation under a stock boot, read-only, comes before any code that depends on an unobserved behaviour.
