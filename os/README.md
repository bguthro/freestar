# Freestar OS image

The Freestar root: Debian 13 (trixie) armhf, systemd, built as a zstd
squashfs. Design: [`docs/superpowers/specs/2026-12-04-userspace-os-design.md`](../docs/superpowers/specs/2026-12-04-userspace-os-design.md).
Current plan: [`docs/superpowers/plans/2026-12-04-freestar-p2-first-boot.md`](../docs/superpowers/plans/2026-12-04-freestar-p2-first-boot.md).

Docker Desktop must be running. Everything is built from public sources: no
ZWO file is in this directory or in the images it builds. At run time the
host takes the Wi-Fi driver and firmware, the NPU driver and ZWO's daemons
from the unit's own stock root (p6).

## Layout

| path | what |
|---|---|
| `build.conf` | the pinned inputs: Debian snapshot, suite, architecture |
| `packages.txt` | the host's packages ([`docs/research/stock-host-contract.md`](../docs/research/stock-host-contract.md), "Stand-ins") |
| `overlay/` | files copied into the root: units, scripts, configs |
| `build.sh`, `lib.sh`, `Dockerfile` | the root image build |
| `initramfs/` | the initramfs `init`, and the script that packages it for the kernel build |
| `dev/` | the P2 development install, over SSH |

## Build

The repo-root `Makefile` also has `make check` (`cargo test` and clippy for every daemon, then the Python tests; on Linux it needs `libx264-dev`). It wraps the steps below: `make root`, `make package`, `make verify`,
`make install UNIT=<host>`, or `make release UNIT=<host>` for all four. Run `make -n <target>` to see the commands.

1. **Kernel and modules** (`tools/kernel/README.md`): `build.sh` into
   `out/p2`, then `build-exfat.sh` and `build-zwo-drivers.sh` into
   `out/p2/extra`, and `build-bcmdhd.sh` (our Wi-Fi driver) into
   `out/p2/insmod-only`.
2. **Root image:**
   ```sh
   os/build.sh out/p2 out/os
   ```
   This writes `out/os/root-<version>.sqfs` with its `.sha256`, and
   `out/os/busybox`.
   - It fails above 400 MiB (spec §7.1). The first build was 97 MiB.
   - Two builds from the same commit give the same bytes (OBSERVED
     2026-12-05; `os/check-reproducible.sh` checks it). The version is
     `<commit date>-<sha7>`, with `-dirty` for an uncommitted tree.
3. **Initramfs, then a kernel with it embedded.** Always regenerate the initramfs from the current `os/initramfs/init` first: a stale `out/initramfs` (2026-12-14: the P2 one) builds a kernel that boots stock unless armed with a one-shot flag, so a release installed with it comes up on stock and needs a p3 flash to recover. Compare `diff out/initramfs/init os/initramfs/init` before building.
   ```sh
   os/initramfs/build.sh out/os/busybox out/initramfs
   docker run --rm -v seestar-kernel-src:/src:ro -v seestar-kernel-obj-gcc6:/obj \
     -v "$PWD/tools/kernel":/cfg:ro -v "$PWD/out/initramfs":/initramfs:ro \
     -v "$PWD/out/p2i":/out -e INITRAMFS_CPIO=/initramfs/initramfs.list \
     seestar-kernel-build:gcc6 /cfg/build.sh /src/v2.2.5e /cfg/seestar-s50.config /out
   ```
4. **Boot image:** the unit's own stock `boot.img`, with only the kernel
   replaced (`tools/kernel/README.md`, "Making a bootable image"):
   ```sh
   cd tools && python -m freestar_recovery.bootimage replace ../out/stock/boot.img \
     ../out/boot-freestar.img --image kernel --data ../out/p2i/zImage
   ```

## How it boots (P2 development layout)

- **Stock p6 stays the stock root.** A folder, `p6:/freestar/`, holds
  `roots/<version>.sqfs`, `current` (one line, the version) and `overlay/`
  (the root's writable layer, so `apt install` persists).
- **The initramfs boots stock unless armed.** Arming means
  `/home/pi/freestar/boot-freestar` exists on p5. The initramfs deletes the
  flag and syncs **before** trying Freestar, so a hang is never retried: the
  next power-up boots stock. Anything it sees fail also falls back to stock.
  Each armed boot appends to `/home/pi/freestar/boot.log`. An ordinary
  boot only reads p5 (stock `rc.local` reformats p5 if it fails to mount).
- **Inside Freestar:**
  - `/run/freestar/stock-p6` is stock p6, read-only;
  - `/run/freestar/system` is `p6:/freestar`, read-write;
  - Wi-Fi (the unit's `bcmdhd`, or ours for one boot, below) and SSH come
    up first, with stock's host keys and hostname;
  - the camera stack loads after the network (`freestar-camera.service`):
    stock's modules, plus our open `imx462` and `video_rkcif`;
  - ZWO's daemons run unchanged in the **stock world**
    (`freestar-stock-world.service`, `stock-world.sh`). That is a chroot of
    stock p6 with a RAM upper layer. It shares the host's namespaces,
    `/run` and `/tmp`. Its `/dev` is filtered (no eMMC, loop or raw-memory
    nodes) and its OTP file is masked. Its binds are slaves, so nothing it
    mounts reaches the host.
- **Trying an open driver for one boot:** list module names, one per line,
  in `/home/pi/freestar/try-open`. At the next Freestar boot,
  `early-modules.sh` deletes the file and syncs before loading anything, so
  the trial covers that boot only, then:
  - `bcmdhd`: loads ours (`/usr/lib/freestar/modules/bcmdhd.ko`, built from
    public source, 101.10.361.28) instead of the unit's. If ours fails to
    load, the unit's loads instead. Ours sits outside `/lib/modules`, so
    nothing else ever loads it.
  - `ak09915`: the camera unit loads our compass driver instead of stock's.
  - `wifi-firmware`: Wi-Fi reads its firmware from Freestar's own copy of
    the unit's files (`p6:/freestar/firmware/`), instead of from stock p6.
    The copy is made from stock p6 on the first boot without one, checked
    against its `SHA256SUMS` every boot, and made again if it fails; the
    files and the test S50's checksums are listed in
    `/usr/lib/freestar/wifi-firmware.manifest`. No public copy of these
    files exists, so each unit's own are used.

  ```sh
  ssh pi@HOST 'echo bcmdhd > ~/freestar/try-open && sync && sudo reboot'
  ```
  If Wi-Fi doesn't come back, power-cycle: the next boot loads the unit's
  driver again.
- **Host daemons never run on a file in `/home/pi`.** They are newer than
  stock's, and anything they wrote there might not be readable by stock
  (`docs/validation/userspace.md`, the 2026-12-05 incident). They use copies
  in `/run/freestar`: `wpa-conf.sh` and `hostapd-conf.sh`.

## Development install (owner present)

> **ZWO firmware updates are blocked during a Freestar session.** An update
> accepted there would write its `/home/pi` parts to p5, but its p6 and p3
> parts would be lost, leaving mismatched versions on the next stock boot. So
> Freestar blocks the update (see "ZWO's upgrade is blocked while Freestar
> runs" below), and the phone app can be used; if it offers an update, the
> update fails harmlessly. To take an update, boot the stock software.

```sh
os/dev/install-dev.sh seestar.local out/os/root-<version>.sqfs --flash-boot out/boot-freestar.img
ssh pi@seestar.local 'mkdir -p ~/freestar && touch ~/freestar/boot-freestar'   # arm ONE boot
ssh pi@seestar.local sudo reboot
```

- `install-dev.sh` remounts stock `/` read-write only for the copy, and
  checks sha256 on the scope.
- `--flash-boot` writes p3, after checking it is the `boot` partition, and
  reads it back.
- **If stock can't rejoin your Wi-Fi after a Freestar boot**, don't use the
  app (it upgrades the firmware). Join the scope's own AP, `ssh pi@10.0.0.1`,
  and compare `/home/pi/wpa_supplicant.conf` with the copy in the p5 backup.
- **Back to stock:** power-cycle, or reboot without arming. To restore stock
  p3 as well: `os/dev/install-dev.sh seestar.local - --flash-boot out/stock/boot.img`
  (stock sha256 `b61262ba…`), or `freestar-restore`.

## Updates and rollback (P3)

`docs/superpowers/plans/2026-12-05-freestar-p3-updates-and-wifi.md`,
`docs/validation/updates.md`.

- **Boot Freestar by default:** `touch /home/pi/freestar/enabled`. The
  initramfs counts boots in `p6:/freestar/tries`; `freestar-confirm.service`
  resets the count once the stock world is up and wlan0 or uap0 has an
  address. After two unconfirmed boots, a new release rolls back to the
  previous one; a confirmed release boots stock once, then Freestar again.
  A new release still unconfirmed 10 minutes after boot reboots itself.
  A new release is confirmed only if the updater and the guider are running and have not restarted over a 90 s wait
  (`daemons-stable.sh`, D91), so its first boot brings the camera hand-over up that much later.
- **Commands on the scope:** `freestar status`, `sudo freestar rollback`,
  `sudo freestar stock` (stop booting Freestar, reboot), and
  `sudo freestar install PKG`.
- **Making a release** (on the computer; the key is
  `~/.config/freestar/release-key.pem`, back it up):
  ```sh
  os/update/freestar-release build --zimage out/p3i/zImage \
    --root out/os/root-<version>.sqfs --out out/release
  os/update/freestar-release verify out/release/freestar-<version>.iscope.sign
  ```
  Deliver it over SSH: copy it to `/home/pi/` and run `sudo freestar install`.
  Its reboot is an ordinary one: it boots stock unless Freestar is `enabled`
  (or you arm one boot with `touch /home/pi/freestar/boot-freestar` first).
  `--no-reboot` leaves the unit up, for work on the new release's layer first.
  The OTA route through ZWO's updater is not built yet.
- **After an install, check the shapes** (scope up, parked, hand-over on, wheel open; it starts and stops a short star view):
  `uv run --with cryptography --with jsonschema --with pyyaml python tools/validation/spec_shapes.py control <unit> --key <pem>`, then the same
  with `guider <unit>`. It compares replies and events with the seestar-spec catalog and exits 1 on a wrong type, an error code the spec does not
  list, or a key it does not name. The known differences (`get_pixel_scale`, `scope_get_beep_volume`, and the keys of ours the spec lacks) are in
  `docs/validation/spec-shapes-2026-12-21.md`; a new line there is the thing to look at. `tools/README.md` has the details.
- **The journal survives an install.** An install resets the root's writable layer, where journald writes by default, so `freestar-journal.service`
  (`persist-journal.sh`) binds `/home/pi/freestar/journal` (p5) over `/var/log/journal` early in each boot, after copying across what journald had
  already written without overwriting anything on p5; `journald.conf.d/freestar.conf` caps it at 48 MB and keeps 100 MB of p5 free.
  Every install gives the root a new machine id, and journald keeps one directory for each, so a plain `journalctl` shows only the boots since the
  last install; to read all of them use `sudo journalctl --file='/home/pi/freestar/journal/*/*.journal' --list-boots` (and `-b -1`, `-u`, `--since` with it).
  Added 2026-12-21, seen on the unit the same day (release 714 listed the boot before it); lost logs were found when a stock crash could not be read.
  Each boot also prunes `/home/pi/freestar/journal` to this boot's machine id and the two newest others (`KEEP_OLD`): journald caps each id's directory
  alone, so a day of installs left 14 of them, 201 MB, p5 at 86%, and the stock imager answered `Initialise` `disk is full` (208) to a stack start.
- **The stock imager's crash reports survive a reboot.** Its crash handler writes `/tmp/zwo/log/crash_<process>_<time>/` (a minidump, a manifest and
  a copy of its log) to RAM. `freestar-keep-crashes.timer` runs `keep-crashes.sh` every 30 s: each finished report (one with its manifest) is copied
  to `/home/pi/freestar/crashes/` as the manifest, the dump and `log-tail.txt` (the last 40 log lines, which end on the request it died on), mode
  0600 for root only; the newest 20 stay. The log tail can hold request bodies, so read it on the unit and never commit it.
- **The journal can be posted to a VictoriaLogs server.** `freestar-logship.service` (`logship.py`) runs only when
  `/home/pi/freestar/logship.url` exists (one line, `http://host:port`; it is on p5, so installs keep it, and it is never in the repo). It sends
  the whole journal, labeled `app=freestar` and `unit`, in batches to `/insert/jsonline`, and saves its place in `logship.cursor` after each batch
  the server accepted, so an outage loses nothing. It is a soft failure by design: it needs no network, nothing is ordered after it, an unreachable server
  only makes it retry (every 5 s, backing off to a minute), and it runs at low CPU, I/O and memory priority (`Nice=15`, `MemoryMax=64M`). It starts at this boot when there is no cursor. Query it with `{app="freestar", unit="freestar-front.service"}`.
- **Releases cannot be stacked:** `freestar install` refuses while the
  current release is unconfirmed (it would drop the last confirmed one).

- **ZWO's upgrade is blocked while Freestar runs.** The updater unpacks into
  `/tmp/zwo/update` and installs into p5 and p6; in the stock world p6 is a
  RAM layer, so an upgrade run there kept the p5 half and lost the p6 half
  (2026-12-06, `docs/validation/updates.md`). `stock-world.sh` mounts an empty
  read-only tmpfs on that directory inside the world, so an upgrade fails at its
  first write. To upgrade: reboot **without** arming Freestar (stock software),
  run ZWO's upgrade there, then reinstall Freestar's kernel if p3 changed.

### The updater daemon (freestar-updater)

`freestar-updater` is Freestar's open replacement for ZWO's `zwoair_updater`. It is a
Rust program (`daemons/updater/`, written from `seestar-spec` only) that serves the
updater protocol on TCP 4350 (JSON) and 4361 (raw upload). `freestar-updater.service`
starts before the stock world, so it binds both ports first and ZWO's own updater cannot.

An upload goes to `p6:/freestar/upload/`, then `freestar install PKG --check` classifies it
and `freestar install PKG --no-reboot` installs it; the unit then reboots into the new release
(`pending`, confirmed as usual). A ZWO package is refused with a failing `Update` event, and
nothing is installed (the upload is deleted). The `/tmp/zwo/update` block in the stock world stays as a second layer.
It never parses a package itself. Limits: 2 connections per port, 15 s idle, a 10 s idle
limit on an upload, files up to the gate's 416 MiB.

Build: the Docker image carries a pinned Rust 1.94.1 and the armhf cross compiler; the crate
builds from vendored sources, offline (`os/build.sh`). Host tests: `cd daemons/updater && cargo test`,
and `tools/tests/test_updater_conformance.py` checks the wire output against the vendored
seestar-spec catalog.

### The file server daemon (freestar-fileserver)

`freestar-fileserver` is Freestar's open replacement for ZWO's `zwoair_file_server`: a Rust
program (`daemons/fileserver/`, written from `seestar-spec` only) that serves the album's
downloads and the `/ai_process` uploads on TCP 80. `freestar-fileserver.service` starts before
the stock world, as user `pi` with only the capability to bind port 80, so it holds the port first
and ZWO's own file server cannot. It serves `/boot/Image` read-only and writes only under
`/tmp/zwo/Image` (the stock world's `/tmp` is the host's, bound in by `stock-world.sh`). Build and
tests are as for the updater: vendored crate (`httparse`), offline cross-build in `os/build.sh`,
`cd daemons/fileserver && cargo test`.

### The discovery daemon (freestar-discovery)

`freestar-discovery` answers the phone app's LAN scan (`scan_iscope` on UDP 4720) in place of the
stock imager's responder: a Rust program (`daemons/discovery/`, written from `seestar-spec`, with
the owner's recorded exceptions for board strings and the lock's setting path names) that builds
each reply from the host (license, AP configuration, interface address, the settings file, the
kernel's socket table), never from a ZWO daemon. `freestar-discovery.service` starts before the
stock world, as user `pi` with no capability, so it holds UDP 4720 first; the stock imager carries
on without that port (OBSERVED 2026-12-07). It runs only under a Freestar boot: on a stock boot
ZWO's own responder answers. Which model the scope is comes from `/proc/device-tree/model` looked
up in `/usr/lib/freestar/models.json` (data, so a new model is a new row). A field with no source
is left out of the reply. Tests: `cd daemons/discovery && cargo test`.

### The guider daemon (freestar-guider)

`freestar-guider` is Freestar's replacement for ZWO's guider: a Rust program (`daemons/guider/`, written from `seestar-spec` and
from captures of the stock guider, never from a ZWO binary) that answers the guider's JSON port (TCP 4400), owns the mount's serial
line (`/dev/ttyS3`) and offers the serial bridge (4030, 4040). `freestar-guider.service` starts before the stock world and holds
its ports first. ZWO's watchdog starts the real guider whenever no process is named `zwoair_guider`, so `stock-world.sh`
bind-mounts a stub script (`zwoair-guider-stub.sh`, which only sleeps and ignores its arguments) over
`/home/pi/ASIAIR/bin/zwoair_guider` inside the stock world: no ZWO file is edited, and the real guider never runs. The world's
`/dev` has no `ttyS3`. The guiding workflow runs against a simulated star for now (`daemons/guider/README.md`). Design:
`docs/validation/guider-stock-world-without-guider.md`. Tests: `cd daemons/guider && cargo test`,
`tools/tests/test_guider_unit_wiring.py`.

### The image-filer daemon (freestar-image-filer)

`freestar-image-filer` answers the album and file socket (TCP 4801) in place of the stock imager's file channel:
thumbnails, file downloads, FITS and AVI to JPEG conversion and the log bundles. A Rust program
(`daemons/image-filer/`, written from `seestar-spec` and from replies observed on the unit, never from a ZWO
binary) that serves the image store on `/boot/Image` and nothing outside it. `freestar-image-filer.service`
starts before the stock world, as user `pi` with no capability, with `/boot/Image` the only writable path (for the
thumbnails it makes) and the `systemd-journal` group so the log bundle can read the kernel, `dhcpcd` and
`dnsmasq` journals. It runs only under a Freestar boot. FITS-only users switch the thumbnail writing off with
`{"thumbnails":"never"}` in `/home/pi/freestar/image-filer.json`. Tests: `cd daemons/image-filer && cargo test`.

## Versions

Releases are numbered `0.MINOR.PATCH` (pre-1.0), taken from git tags (decided
2026-12-06): `os/lib.sh freestar_version` reads the newest `v*.*.*` tag.

| Build of | Version | Note |
|---|---|---|
| the commit tagged `v0.3.0` | `0.3.0` | a release; what you tell people |
| 14 commits after it | `0.3.0-14-gf299622` | a development build; names its commit |
| a tree with edits | `...-dirty` | never packaged as a release |
| before any tag | `0.0.0-271-gf299622` | commits so far |

Rebuilding a commit gives the same version and the same bytes. To cut a
release: bump MINOR for a new capability, PATCH for a fix, then
`git tag -a v0.3.1 -m "..." && git push origin v0.3.1` and build from that
commit. Releases already on units keep their old names
(`YYYYMMDD-<sha7>`, for example `20261205-f299622`); the format check accepts
both. The letters A, B, C in `docs/validation/` were shorthand for three such
builds, not versions.

## Build time

`build.sh` prints `build-time: STAGE Ns` as each stage finishes. Two things are kept between builds, in Docker volumes:

- `freestar-rust-target`: cargo's output (each `/build/rust-*` is a link into it), so a rebuild recompiles only the crates whose sources changed.
- `freestar-base-root`: the Debian root before anything of ours goes in (the packages, the stock gids, the pi user), as a tar named by a hash of the package list, the snapshot date, `lib.sh`,
  the `build_base` function and the mmdebstrap version. Change any of those and the next build makes a new base (about 5 minutes) and drops the old one. The release pass starts from the base
  and adds the overlay, the kernel modules and our binaries, and installs no packages.

Measured 2026-12-13: cold, about 8.5 minutes (Rust 195 s, Debian root 296 s, squashfs 9 s). With both caches warm and nothing changed, 28 s (Rust 3 s, release pass 15 s, squashfs 7 s).
The cached image is the same as a full build's: Rust cache, same sha256; split root, the same 9,243 files and the same contents, differing only in `/etc/freestar-version` (and the `/dev` directory
timestamp, now clamped to the snapshot date). To start from nothing: `docker volume rm freestar-rust-target freestar-base-root`.
