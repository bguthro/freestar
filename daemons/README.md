# Freestar daemons

Open replacements for ZWO's daemons, one at a time, written clean-room from
[`seestar-spec`](https://github.com/zmerlynn/seestar-spec) (a separate CC0 repository; the behavior of the wire
protocols; never from ZWO binaries, scripts or decompilations). Each runs on the Freestar
host, beside the stock world, and takes over its ports by starting first. The design is
in `docs/superpowers/specs/2026-12-04-userspace-os-design.md` (§6) and the main design
(§4, "application layer").

| Daemon | Replaces | Ports | Status |
|---|---|---|---|
| [`updater/`](updater/README.md) | `zwoair_updater` | TCP 4350 (JSON), 4361 (raw upload) | built, host-tested, run on the unit 2026-12-06 (bind-first, upload, refusal) |
| [`fileserver/`](fileserver/README.md) | `zwoair_file_server` | TCP 80 (HTTP) | built, host-tested, run on the unit 2026-12-07 (bind-first, downloads, uploads) |
| [`discovery/`](discovery/README.md) | the imager's `scan_iscope` reply | UDP 4720 | built, host-tested, run on the unit 2026-12-07 (bind-first, parity, hostile datagrams, phone app, lock) |
| [`image-filer/`](image-filer/README.md) | the imager's album and file socket | TCP 4801 | built, host-tested, run on the unit 2026-12-07 (log upload from the app not exercised) |
| [`front/`](front/README.md) | the imager's signed handshake and `rpc1` encryption on 4700 (relays to the stock imager); with the camera hand-over on, also the camera methods, the app's goto (with slew progress and the target's name) and view plans; guest mode and the master client | TCP 4705 (outside 4700 redirected to it) | on the unit since the hand-over (2026-12-14); the app runs through it (`docs/validation/app-run.md`) |
| [`system/`](system/README.md) | the imager's system methods that Freestar answers or refuses (stage 1; fed by the front) | TCP 4706, loopback only | on the unit as `freestar-system.service` (getters, time, `set_setting` write-through, battery metrics, the opt-in low-battery park) |
| [`solver/`](solver/README.md) | `freestar-solved` on loopback 4750 (JSON lines), and the command `freestar-solve`: plate-solve saved frames against tiles in `/boot/Image/freestar/solver/`, or by stock's astrometry.net where there is no tile | none | both are on the unit (0.3.1-236) |
| [`camera/`](camera/README.md) | `freestar-camerad` (owns the sensor, frames over a socket or shared memory; writes refused controls again), `freestar-viewd` (the live view: 4800 frames, the scenery and Moon video over RTSP with the hardware encoder) and the command `freestar-capture` (raw frames as stock-format FITS) | camerad and viewd: Unix sockets; viewd also TCP 4810 and RTSP 4555; the command: none | all three on the unit; the hand-over runs the two daemons (`docs/validation/camera-on-unit.md`, `docs/validation/hardware-encoder-on-unit.md`) |
| [`imaging/`](imaging/README.md) | `freestar-stackd` (the live stack with a frame quality gate, dark library, bias and flat frames (made on a unit through the front, not yet from the app), a hot-pixel map (made on a unit) and star auto-focus service, and the labels of a saved picture (the album's Mark button); it also runs on a unit with no solver tiles), the commands `freestar-stack` (stack saved sub-frames; also star trails and a satellite streak picture from them), `freestar-focus` (move the focuser) and `freestar-mosaic` (join a mosaic's tiles) | stackd: a Unix socket | on the unit; a 75-minute stack through the front ran with no drops (`docs/validation/stack-on-unit.md`, `docs/validation/night-2026-12-18.md`) |
| [`optics/`](optics/README.md) | `freestar-opticsd`: the only mover of the filter wheel and the focuser while the camera hand-over is on; the front sends it the app's wheel and focus methods | a Unix socket | built and host-tested; the app controls, homing and a star autofocus have been seen on a unit; a dark run has not |
| [`alpaca/`](alpaca/README.md) | ZWO's Alpaca server (`/etc/zwo/Alpaca`) | TCP 11111, UDP 32227, while the app's switch is on | all five devices run on the unit, N.I.N.A. (PINS) on the sky; passes ConformU without errors and slews from Stellarium indoors |
| [`telemetry/`](telemetry/README.md) | a library, not a daemon: metrics with a Prometheus text endpoint, used by `freestar-stackd` and `freestar-camerad` behind `--metrics ADDR` | the address given | built, host-tested |
| [`events/`](events/README.md) | a library, not a daemon: one constructor per event shape the daemons send, a registry of every spec event (ours, stock's, not applicable, to build), and a copy of the spec's event schemas the constructors are tested against | none | built, host-tested; daemons move their emitters to it one at a time |
| `os/overlay/usr/lib/freestar/usbnet.py` (Python) | the "Interface mode" switch: the USB-C port as a device or as a host for an Ethernet adapter | Unix socket, from the front | [design](../docs/superpowers/specs/2027-01-01-usb-host-role-design.md); host-tested; on the unit from the app's switch |

`freestar-system.service` starts after the stock world and sends READY only once it has seeded its write-through
values from the stock imager. The front `Wants=` it without waiting for it, and sends every method to the stock
imager whenever 4706 does not answer (except `refuse` methods, which the front then answers itself with their
refusal). Rollback is `to_stock` in `/home/pi/freestar/front.json`:
`"to_stock": ["group:info", "group:time", "group:settings"]`, then `sudo systemctl restart freestar-front`. Every method
Freestar answers then goes to stock (the `refuse` methods stay refused), across reboots and release installs, while the
daemon runs idle. Checked on the unit 2026-12-10 (`docs/validation/system-on-unit.md`).
`sudo systemctl stop freestar-system` also sends everything to stock, but only until the next boot. `mask` does not work, because the unit
file itself is at `/etc/systemd/system/freestar-system.service`. `disable` does not work either, because
`freestar-front.service` `Wants=` the daemon. To bring the daemon back, remove `to_stock` and restart the front; after a
`stop`, use `sudo systemctl start --no-block freestar-system`. A plain `start` blocks until seeding finishes, which is
for ever while the stock imager does not answer (`TimeoutStartSec=infinity`). The image installs `system/classification.json`
as `/usr/share/freestar/system-classification.json`, which both daemons read.

Guider (4030, 4040, 4400): on the unit since release `0.3.1-94` (`docs/validation/guider-on-unit.md`, `daemons/guider/README.md`); the app's open arm, joystick and goto and the front's goto and view plans run on it. After opening the arm it leaves both axes at 1x (D92; seen on the unit). In EQ mode on a wedge it has run indoors (arm, goto, joystick, tracking across the meridian, park), not on the sky. It warns (alert and voice prompt, honoring the sound setting) when the joystick pushes into a mount limit. Guiding (plan 3) is built against a simulated star and host-tested; 4500 is not started. Pulse guiding for Alpaca (`scope_pulse_guide`) is built and host-tested, not yet on a unit. The serial bridge (4030, 4040) is parked until the guider is replaced, because the guider holds the mount line exclusively (`docs/superpowers/specs/2026-12-07-serial-bridge-parked.md`).

## Conventions (for the next daemon)

- **Language:** Rust (stable, pinned in each crate's `rust-toolchain.toml`), blocking sockets,
  no async runtime unless a daemon needs one. Dependencies come from the registry, pinned by
  `Cargo.lock` and built with `--locked` (a persistent cargo cache volume keeps the build fast).
- **Layout:** `src/protocol.rs` (pure wire layer), the I/O around it, `tests/` for loopback
  integration tests, `spec/` for the vendored CC0 catalog copy with its commit in `REVISION`.
- **Spec rule comments:** each handler cites the seestar-spec rule it implements (`R5a`...).
  A gap in the spec goes back to the spec's maintainers; it is not filled from a binary.
- **Tests:** written failing first; a conformance test validates real wire output against the
  catalog schemas (`tools/tests/test_updater_conformance.py`).
- **Safety:** a daemon never touches p1, p3 or p6 itself; it calls Freestar's own tools.
- **Image:** `os/build.sh` cross-builds each crate for armhf and `os/overlay` carries its unit.

## Coverage

`cargo llvm-cov --summary-only` in a crate (needs `cargo install cargo-llvm-cov`) prints line coverage. Measured 2026-12-14: every
crate is at 85 to 99% of lines. `main.rs` files are mostly start-up glue that only runs on the unit; keep decisions (argument parsing,
socket binding, report formatting) in functions the tests reach, as `freestar-stackd` and `freestar-opticsd` do.
