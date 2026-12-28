# freestar_recovery tools

Host-side backup/restore for a Seestar's eMMC: `freestar-backup` images the
system partitions to your machine; `freestar-restore` writes them back, over SSH
(`dd`) or over the USB-C Rockchip download channel (`rkdeveloptool`). Python
≥3.11, standard library only (plus `rkdeveloptool` on `PATH` for USB restore).

`ci/build-images.sh` builds the root image and kernel that `.github/workflows/images.yml` hands out (needs Docker; output in `out/ci/dist`).

## Install

From the repo root:

    python3 -m pip install -e tools/     # provides `freestar-backup` and `freestar-restore`

(Or run without installing from `tools/`: the package imports via `conftest.py`
for tests; for real use, install it so the console commands are on your `PATH`.)

## Calling the stock imager from the scope

`unit/replay_camera.py` stands in for the camera service with saved sub-frames, so the live stack runs on real stars indoors (how: `docs/validation/replay-on-unit.md`).

`unit/rpc.py` sends one method to the imager on the scope's `127.0.0.1:4700` and prints what comes back. From the repo root:

    scp tools/unit/rpc.py pi@seestar.local:/home/pi/
    ssh pi@seestar.local python3 rpc.py get_wheel_position

Params are JSON (`set_wheel_position "[0]"`; quote them for the remote shell too). A third argument is how many seconds to listen (default 2).

## Backup

> **Which backup method?**
> - **SSH (default) — for a healthy, booting device.** Simplest (no USB mode switching),
>   and the stronger integrity check: each image is hashed *on the device* and
>   re-verified on the host. Use it for routine backups. Root is read-only so the
>   snapshot is consistent (`pi`/p5 is mounted read-write, so it may vary run to
>   run; swap/p7 is not imaged).
> - **USB (`--via usb`) — for a non-booting device, or a
>   maximally-consistent snapshot.** Use it to preserve a device that won't boot
>   *before* you reflash it, or when you want every partition read while nothing
>   is mounted or changing, or when SSH isn't available. Trade-offs: host-side
>   hashing only (no on-device digest), you need the RV1126 loader file
>   (`--loader`), and you press the reset button to start. The tool then puts the
>   scope into Maskrom and downloads the loader itself — see
>   [Entering Maskrom](#entering-maskrom-required-for-any-usb-read-or-write). It
>   refuses to read or write from plain rockusb (`reboot loader`), which silently
>   returns `0xCC` past 32 MiB.
> - Either way, **back up while the device is still healthy** if you can — the
>   bundle on your machine is what makes recovery possible later, and (unlike SSH
>   *restore*) an SSH *backup* is perfectly fine for that.

    # Full system backup — the system partitions (p1–p6) + GPT + the pre-partition
    # region + device-unique files. Excludes the ~51 GB exFAT data partition and
    # the swap partition (p7).
    freestar-backup --user <user> --host seestar.local --out ~/freestar-backup

    # Also include the data (images) partition:
    freestar-backup --user <user> --out ~/freestar-backup --include-data

    # Verify an existing bundle offline (no device needed); exit 1 on any mismatch:
    freestar-backup --verify-only ~/freestar-backup

Notes:
- The device's root filesystem **must be mounted read-only** (stock state). The
  tool refuses to back up a read-write root, so the snapshot is consistent.
- Each region is imaged in a single pass and SHA-256'd on the device, then
  re-verified on the host; a `manifest.json` (sizes, sha256, partuuid,
  `start_sector` per image) is written into the bundle dir.
- The S50 system set is ~6 GB. `--host` defaults to `seestar.local`.
- **Swap (p7) is not imaged.** Its contents are volatile paged-out RAM —
  meaningless to back up (they differ every boot) or restore (restore refuses
  active swap), and the partition is recreated at boot. Its geometry is still
  preserved in the GPT (`preamble.img`/`backup_gpt.img`). Device-unique files
  that are absent on this unit (e.g. ASIAIR-specific files) are skipped with a
  warning rather than aborting the backup.

### Backup marker

After an SSH backup whose every image verified, `freestar-backup` writes
`/home/pi/freestar/backup-marker.json` to the scope (on the `pi` partition,
which survives updates). It records the format (1), the tool version, when
the backup was made, how it was acquired, the sha256 of the bundle's
`manifest.json`, the sha256 of every partition image, and `unit_id`: the
sha256 of the scope's eMMC CID (`/sys/block/mmcblk0/device/cid`), which
identifies the scope. Only the hash is stored, never the CID. SSH backups
also record `unit_id` in `manifest.json`. Freestar's first
install will refuse to run unless the marker matches the unit, so nobody
installs without a backup of that exact scope.

- A backup that fails, or any image that doesn't verify, leaves no marker.
- `--no-marker` skips writing it.
- If the marker write fails after a good backup, the backup is still
  usable: the tool exits 1 and prints the command to rerun.
- For a bundle made over USB (no SSH during the backup), boot the scope
  normally, then:

      freestar-backup --write-marker ~/freestar-backup --user pi --host seestar.local

  That checks the whole bundle first (`--deep`), and writes nothing if any
  image is wrong, if the scope's ID can't be read, or if the bundle records a
  different scope's ID. A bundle with no ID (USB, or older) is accepted with
  a note, and the marker records the scope's ID.

### Compressing a bundle (`--compress`)

By default each partition is one raw `.img`. An S50 system bundle is about
6 GB, which is slow to move over a network. With `--compress` (needs the
`zstd` command on `PATH`), each image is stored as `<name>.img.zst` instead.
That's about 2.4× smaller overall: rootfs to about 40 %, zero and boot regions
to about 9 %. It works with `--via ssh` and `--via usb`:

    freestar-backup --user <user> --out ~/freestar-backup --compress

- Each image is read and checked against the device's hash as usual, then
  compressed. The `.zst` is decompressed again and must reproduce that hash
  before the raw `.img` is deleted. At most one raw image exists at a time.
- In `manifest.json`, `sha256` and `size_bytes` still describe the **raw**
  partition content. `compression` (`"zstd"`) and `stored_sha256` (the `.zst`
  file) are added. Manifests without these fields are uncompressed bundles.
- `freestar-backup --verify-only DIR` checks each `.zst` against
  `stored_sha256` without decompressing. Add `--deep` to also decompress and
  check the raw content.
- `freestar-restore` decompresses each target into a scratch directory, with
  the free space checked first, and checks the raw sha256 and size **before
  any write**. Then it writes and removes the scratch copy. Use `--scratch-dir`
  when the system temp directory is small, or when the bundle is on a network
  mount. `--dry-run` checks `stored_sha256` only.
- For manual `rkdeveloptool wl`, decompress first: `zstd -d <name>.img.zst`.

An existing uncompressed bundle can still be archived by hand:

    tar -C ~ -cf - freestar-backup | zstd -3 -T0 -o freestar-backup.tar.zst
    shasum -a 256 freestar-backup.tar.zst > freestar-backup.tar.zst.sha256

### Backup over USB-C (Maskrom)

    # No --user needed. Battery out, hold reset, plug in USB-C (~5 s), then:
    freestar-backup --via usb --out ~/seestar-usb-backup --loader rv1126_loader_v1.16.111.bin
    freestar-backup --via usb --out ~/seestar-usb-backup --loader <loader> --include-data

The tool prepares the device itself (`prepare_maskrom`): it waits for the
Rockchip device; if `ld` says `Loader` it runs `rd 3` and waits for `Maskrom`; if
`rfi` doesn't work yet it runs `db <loader>`; then `rfi` must succeed. It is
idempotent: a device already in Maskrom with the loader running is used as is.
Any other mode is refused. Before reading, the flash size reported by `rfi` must
equal the GPT's device size, or the backup is refused. Validated end-to-end on
2026-12-02: starting from `Loader`, a 5.6 GB system backup completed in under
6 min; every image except the read-write `pi` SHA-256-matched the SSH bundle.

The device is left in Maskrom afterwards: `rkdeveloptool rd` (with the battery
out this leaves it off), reinstall the battery, press power.

Differences from the SSH backup:
- Integrity is **host-side SHA-256 only**; there is no on-device digest.
- The `backup_gpt` image is best-effort: the tool warns on stderr if its
  `EFI PART` signature is missing. On the S50 the signature is known to be there,
  so **treat that warning as a failed read**: it is exactly what a plain-rockusb
  (32 MiB-capped) run produces. The primary GPT in `preamble.img` is
  authoritative.
- `device_files` is empty (no filesystem access over USB).
- The manifest records `acquisition: "usb-loader"` but is otherwise the same
  bundle format, so a USB bundle restores through the normal paths and can be
  checked with `--verify-only`.

## Restore (quick reference)

> **Which path for which situation — read this first.**
> - **SSH restore is NOT brick recovery.** It needs a booting, SSH-reachable
>   device, so it only helps *revert a change on a device that still boots*
>   (e.g. undo a userspace experiment). A truly bricked (non-booting) device
>   has no SSH — the SSH path cannot save it.
> - **USB restore (`--via usb [--offline]`) in Maskrom is the recovery path.**
>   It talks to the SoC's BootROM download mode over USB-C with no OS running,
>   so it works on a non-booting device. `--offline` plans from the device's own
>   GPT, needing no SSH at all. It must run in **Maskrom with the loader
>   downloaded**, never plain `reboot loader` rockusb, which can't reach past
>   32 MiB (i.e. `recovery`, `pi`, `rootfs`).
> - **Back up while the device is healthy** (SSH backup is fine here — only SSH
>   *restore* is useless for recovery). The bundle lives on your machine, so
>   recovery later never needs the device to boot.
> - **Entering recovery on a non-booting device (design R2).** Software-only, no
>   case opening, validated on hardware 2026-12-02: reset button + USB → U-Boot
>   rockusb → `rkdeveloptool rd 3` → Maskrom → `rkdeveloptool db <loader>`. See
>   [Entering Maskrom](#entering-maskrom-required-for-any-usb-read-or-write).
>   This needs stock U-Boot to still run (it provides the rockusb step); if the
>   bootloader itself is dead the BootROM should fall into Maskrom by itself
>   (expected, not tested). `uboot`/p1 restore stays refused by default.

    # Show the plan, write nothing:
    freestar-restore --bundle ~/freestar-backup --targets pi --dry-run

    # Restore one partition over SSH (prompts for a typed `yes`; add --yes to skip):
    freestar-restore --bundle ~/freestar-backup --targets pi --user <user>

    # Restore over the USB-C download channel (see the detailed flow below):
    freestar-restore --bundle ~/freestar-backup --targets pi --via usb --user <user> --loader <loader>

    # Restore over USB with no SSH (plans from the raw GPT read with `rl 0 34` in Maskrom):
    freestar-restore --bundle ~/freestar-backup --targets pi --via usb --offline --dry-run --loader <loader>

`--targets` takes a comma list or `all` (default). Safety guards refuse: a
foreign device (model / `partuuid` / `start_sector` mismatch — override
`--i-understand-foreign-device`), the `uboot` bootloader (override
`--i-understand-bootloader-risk`), and any oversized, corrupt, whole-disk,
live-root, or active-swap target. `--targets all` excludes `uboot` by default;
over SSH it always includes `rootfs`, which is refused as the live root — restore
`rootfs` via the USB path or the manual procedure below.

## USB-C restore (rkdeveloptool, Maskrom)

The USB-C path is the recovery lifeline for a device whose OS will not boot.
By default `freestar-restore --via usb` builds its restore plan from an SSH
discovery of the device (needs a booting device). With `--offline` it instead
plans from the device's own GPT (read raw with `rkdeveloptool rl 0 34` and parsed by the tool; `ppt` text output is not used because it has no sizes), so it works
on a device that will not boot; see "Offline restore" below. The manual
procedure below remains available. The USB-C path drives `rkdeveloptool` on the host to write partitions by sector offset
(`rkdeveloptool wl <start_sector> <image>`) while the scope is in **Maskrom with
the RV1126 loader downloaded** (see below). A loader blob **is** required: bare
Maskrom refuses `rl`/`wl`/`rfi`, and U-Boot's own rockusb mode can't address past
32 MiB.

### Entering Maskrom (required for any USB read or write)

Validated on an S50 on 2026-12-02 (see
`docs/validation/backup-recovery-validation.md`, section "2026-12-02").
`--via usb` does steps 2–5 itself; you only do step 1 and pass `--loader`. The
manual steps are for `rkdeveloptool` use outside the tool:

1. **Battery out.** Press and hold the reset button on the bottom of the unit,
   plug USB-C into the host (USB powers the board), keep holding ~5 s, release.
   (With the battery in, plugging in USB alone just charges; nothing enumerates.)
2. `rkdeveloptool ld` → `Vid=0x2207,Pid=0x110b … Loader` (U-Boot rockusb,
   32 MiB-capped; **do not read or write here**).
3. `rkdeveloptool rd 3` (reset into Maskrom), then `rkdeveloptool ld` →
   `… Maskrom`. On the RV1126 **both modes are PID `0x110b`**; only the
   `Loader`/`Maskrom` word distinguishes them. Ignore the LEDs.
4. `rkdeveloptool db rv1126_loader_v1.16.111.bin` → `Downloading bootloader
   succeeded.` This loads into RAM only and writes nothing to flash.
5. `rkdeveloptool rfi` must now report 122,159,104 sectors (59,648 MB). Only now
   run `rl`/`wl` or the `--via usb` commands.

To exit: `rkdeveloptool rd`. With the battery out this leaves the scope **off**;
reinstall the battery and press power to boot normally.

**Building the loader** (on macOS too; no `boot_merger` needed): sparse-clone
`rockchip-linux/rkbin` (`RKBOOT/`, `bin/rv11/`), copy `RKBOOT/RV1126MINIALL.ini`
to `config.ini` in the rkbin root, **renumber `LOADER1=`/`LOADER2=` to
`LOADER0=`/`LOADER1=`** (works around an off-by-one in `rkdeveloptool pack` that
otherwise fails with `parseLoader failed!`), then run `rkdeveloptool pack`. The
expected output is `rv1126_loader_v1.16.111.bin`, 313,678 bytes, sha256
`69fd1c0954705d65c9586596ea8d42624c5efb810757c924557773b036577fe2`.

### Obtaining rkdeveloptool

There is no Homebrew formula. Build from source (dependency: libusb):

    # macOS
    brew install libusb pkg-config autoconf automake libtool
    # Debian/Ubuntu: sudo apt install libusb-1.0-0-dev pkg-config autoconf automake libtool build-essential

    git clone https://github.com/rockchip-linux/rkdeveloptool.git
    cd rkdeveloptool
    autoreconf -i && ./configure && make
    sudo make install        # or put ./rkdeveloptool on your PATH

On a newer toolchain the build fails at `main.cpp` with
`variable length arrays in C++ are a Clang extension [-Werror,-Wvla-cxx-extension]`
— the project compiles with `-Werror`, which recent Clang/GCC promote this
warning to. Build with the error downgraded:

    make CXXFLAGS="-g -O2 -Wno-error -Wno-vla-cxx-extension -Wno-vla-extension -Wno-vla"

(macOS note: Homebrew installs `libtoolize` as `glibtoolize`; if `autoreconf`
can't find `libtoolize`, run it with `LIBTOOLIZE=glibtoolize` and add
`$(brew --prefix libtool)/libexec/gnubin` to `PATH`.)

Verify with `rkdeveloptool ld` (prints nothing useful until a device is attached).
(`rkdeveloptool ver` reads the *chip* version from a connected device, so with no
device it prints "Did not find any rockusb device" — that still confirms the build runs.)
On Linux you may need a udev rule for vendor `2207` or to run with sudo.

### Flow (CLI, device still reachable over SSH)

1. Run SSH discovery while the device still boots (`freestar-restore --via usb`
   does this first), or use `--offline`.
2. When prompted, put the device into rockusb: battery out, hold reset, plug in
   USB-C (~5 s). (`ssh <user>@<host> sudo reboot loader` also reaches rockusb;
   that variant is untested with `rd 3`.)
3. `restore_via_rockusb` validates every image first, then `prepare_maskrom`
   brings the device to Maskrom with the loader (`rd 3`, `db`, `rfi`), refuses any
   partition ending past the reported flash, and writes each planned image with
   `wl <start_sector>`.
4. When finished, `rkdeveloptool rd`, reinstall the battery, press power.

### Offline restore (`--via usb --offline`)

    freestar-restore --bundle <bundle> --targets <names> --via usb --offline --dry-run

- Requires `--via usb` and `--loader`; the device must be connected in rockusb
  or Maskrom (the tool brings it to Maskrom with the loader). It needs no SSH or
  running OS, but is not usable without the device. The GPT's device size must
  equal the flash size `rfi` reports. Validated as a dry run on 2026-12-02, from
  `Loader` and again from an already-prepared Maskrom, and in a real brick
  recovery the same day: with `rootfs` deliberately zeroed so the scope would not
  boot, `--offline --targets rootfs` restored it (6 min). The full read-back and
  the on-device sha256 matched the bundle, and the scope booted normally.
- Reads and parses the raw primary GPT (`rl 0 34`; 512-byte sectors, partition
  start/size/name/`partuuid` from the entries). No `--user` is needed.
- `--offline` **implies `--i-understand-foreign-device`** and prints a stderr
  WARNING: model/arch cannot be verified over USB, so identity reduces to
  `partuuid` + `start_sector` + live size (all still enforced from the GPT). You
  are responsible for pointing at the right bundle. Use `--dry-run` first.
  With `--yes`, `--i-understand-foreign-device` must be passed explicitly;
  without `--yes` you still get the typed-`yes` confirmation.
- All destructive-write guards still apply (`uboot` refusal unless
  `--i-understand-bootloader-risk`, oversize vs. live size, etc.).
- Bundles from `freestar-backup --via usb` work here like any other bundle.
  Caveat: a `usb-loader` bundle's manifest has empty model/arch, so restoring it
  over SSH requires `--i-understand-foreign-device`; it is not literally
  restorable "unchanged" over SSH.

### Manual recovery (device will not boot)

1. Put the scope in Maskrom with the loader downloaded
   ([Entering Maskrom](#entering-maskrom-required-for-any-usb-read-or-write)).
   Confirm `rkdeveloptool ld` says `Maskrom` and `rkdeveloptool rfi` succeeds.
2. For each backup image, take its `start_sector` from `manifest.json` and run
   (for a compressed bundle, `zstd -d <name>.img.zst` first and check the
   result's sha256 against `sha256` in the manifest):

       rkdeveloptool wl <start_sector> <image>

   Never write `uboot` unless you intend to replace the stock bootloader.
   Only restore real partitions with `wl`. NEVER `wl` the `preamble` or
   `backup_gpt` images: they are GPT/loader reference images, and writing
   `backup_gpt` at a partition offset would corrupt that partition.
   Read each written range back with `rl` and compare it to the image before
   rebooting (the `misc` write round-trip was validated this way).
3. `rkdeveloptool rd`, reinstall the battery, and press power to boot normally.

### Power-cycle recovery

If the scope is stuck in Maskrom/rockusb or a write is interrupted, power-cycle
it (unplug USB-C and power, wait, reconnect). These modes are not persistent, and
the stock U-Boot is untouched unless `uboot` was explicitly restored, so the
device can re-enter Maskrom and the restore can be retried.

## Non-destructive on-device cross-check (validation)

User-gated; writes nothing to the device. Proves the USB (Maskrom) acquisition
agrees with the SSH path:

1. `freestar-backup --user <user> --out ~/bk-ssh`
2. Battery out, hold reset, plug in USB-C, then
   `freestar-backup --via usb --out ~/bk-usb --loader <loader>`
3. Compare the per-image `sha256` in the two `manifest.json` files. The static
   partitions (`rootfs` (read-only), `boot`, `recovery`, `uboot`, `misc`) should
   match exactly. `pi` (p5, mounted read-write) is read live over SSH but static
   over USB, so its SHA may legitimately differ; treat a mismatch there as
   expected, not a failure. `backup_gpt` and `device_files` may also differ
   (host-side vs live geometry; USB has no filesystem access). `swap` (p7) is not
   imaged by either path, so it never appears in the comparison; its geometry is
   cross-checked through the GPT instead (parse the primary GPT from each
   bundle's `preamble.img` and confirm every partition's `start_sector`, size and
   `partuuid` agree across the two bundles and with the SSH discovery).

The destructive restore validation remains the parent design's user-gated step.
The tests build the S50 GPT in code (`tests/gpt_s50.py`); no captured image is committed.
The `backup_gpt` offset (`AlternateLBA + 1 - 33`) is confirmed against a real
capture: the SSH bundle's `backup_gpt.img` and a Maskrom `rl 122159071` read both
carry the `EFI PART` secondary header and match byte-for-byte.

## Deferred list

`research/deferred_list.py` lists the open rows of `docs/research/deferred.md`: `uv run python -m research.deferred_list [--tag host|indoors|day|night|owner|blocked] [--status open|"partly done"]`,
and `--notes D38` prints one item's notes from `docs/research/deferred-notes.md`. `tests/test_deferred_list.py` checks that every row has its notes and every tag is in the legend.

## Spec shapes (validation)

`validation/spec_shapes.py` checks what we send against the seestar-spec catalog (a checkout at `SEESTAR_SPEC`, default
`~/Development/seestar-spec`): wrong types, error codes and texts the spec does not list, and keys it does not name. `control HOST --key PEM`
runs read-only calls and a short star view through the front on 4705, `guider HOST` runs the guider's getters on loopback 4400 over ssh (never
the ones that return the owner's site), and `events` reads every event literal in `daemons/` (no unit needed). It prints paths and types, not
values. Run it with `uv run --with cryptography --with jsonschema --with pyyaml python validation/spec_shapes.py ...`; it exits 1 on a problem.
First findings: `docs/validation/spec-shapes-2026-12-21.md`.

## Coverage

`uv run --extra dev pytest --cov --cov-report=term` prints line coverage: 85% on 2026-12-14 (1046 tests). Subprocesses are counted
(`patch = ["subprocess"]` in `pyproject.toml`), so scripts the tests run as commands show their real figure. What is still low is
hardware-facing: `validation/drivers/host/{long_exposure,focuser_move}.py`, the device conformance drivers (`pwrled_conf.py`,
`eaf_conf.py`) and the `Scope` class, which need a unit or a seestar_alp checkout. Then `research/system_parity.py` (73%),
`solver/compare.py` (78%) and `solver/build_tiles.py` (79%).

## Event crate tests

`uv run pytest tests/test_events_crate.py` checks `daemons/events`: its registry covers the vendored spec, its samples match the spec schemas, and no daemon builds an event by hand outside the crate (see `daemons/events/README.md`). Needs cargo.
