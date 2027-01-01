<p align="center"><img src="docs/assets/freestar-logo.png" alt="Freestar logo: two gold stars joined by a streak, inside a white ring" width="200"></p>

# Freestar

An open-source operating system for ZWO Seestar smart telescopes — a **right-to-repair / software-freedom** project. The goal is a Seestar that answers to its owner and does everything the stock device does today, with a path to owning the full Linux stack over time.

> **Status:** public and experimental. Freestar boots, updates and rolls back on one S50 (2026-12-05, [`docs/validation/updates.md`](docs/validation/updates.md)). You build it yourself, or [try a prebuilt pre-release](#try-a-prebuilt-build).

## Start here

- **[Project status](docs/STATUS.md)** — a one-page map of what works, what is in progress and what is blocked on what.
- **[Back up your scope](docs/guides/backup.md)** — do this first: a step-by-step guide, for you or your AI agent, from a stock S50 to a checked backup, a second copy, a rehearsed USB recovery, and the backup marker Freestar's installer requires.
- **[Install Freestar](#install-freestar)**, below.
- **[Other models: S30, S30 Pro, S50 Pro](docs/other-models.md)**: Freestar runs only on the S50 today; what it would take for the others, what is known from ZWO's packages and what is not.
- **[Design document](docs/superpowers/specs/2026-11-13-freestar-design.md)** — intent, goals/non-goals, validated hardware facts (S50 / Rockchip RV1126), the parity contract, the brick-safe transition and recovery model (backup/restore + the proven USB-C download-mode lifeline), and the staged roadmap.

## Install Freestar

Freestar runs beside the stock system, not over it. Its root image lives in a
folder on the stock root partition (`/freestar/`). The only stock partition it
replaces is `boot` (p3), and there it changes only the kernel, using your own
scope's boot image. Stock stays bootable, and you can switch back at any time.

> **Before you start, read [Disclaimer and warning](#disclaimer-and-warning).**
> Freestar comes with no warranty, and a mistake can leave the scope unable
> to boot.
>
> **You can use the Seestar phone app with Freestar.** The app may offer a
> firmware update; while Freestar is running, Freestar blocks it, so it cannot
> half-apply. To take a ZWO update, boot the stock software first
> (`freestar` switches back at any time) and update there. See
> [`os/README.md`](os/README.md).

Rather not build it? See [Try a prebuilt build](#try-a-prebuilt-build).

**You need:** a Seestar S50; a Mac or Linux computer with Docker running; SSH
access to the scope as `pi`; and about 10 GB free on the computer (kernel
source and build trees). Commands run
from the repository root. `HOST` is the scope's address (for example
`seestar.local`).

1. **Back up the scope** with [the backup guide](docs/guides/backup.md), all of
   it, including the rehearsed USB recovery. Then unpack your scope's own boot
   image from the backup; step 5 starts from it:
   `mkdir -p out/stock && zstd -d ~/freestar-backup/boot.img.zst -o out/stock/boot.img`.
2. **Build the kernel and modules** with
   [`tools/kernel/README.md`](tools/kernel/README.md) (toolchain image, source
   volume, then `build.sh` into `out/p2`, plus `build-exfat.sh` and
   `build-zwo-drivers.sh` into `out/p2/extra`, and `fetch-bcmdhd.sh` then
   `build-bcmdhd.sh` into `out/p2/insmod-only`). This is a one-time setup;
   after it you only rebuild when the kernel changes.
3. **Make your release key** (once). Your scopes will accept updates signed
   only with it. Back up the private key it prints; it never goes in the
   repository.
   ```sh
   uv run --with cryptography python os/update/freestar-release keygen
   ```
4. **Build the root image, then a kernel with the Freestar initramfs:**
   ```sh
   os/build.sh out/p2 out/os            # out/os/root-<version>.sqfs
   os/initramfs/build.sh out/os/busybox out/initramfs
   docker run --rm -v seestar-kernel-src:/src:ro -v seestar-kernel-obj-gcc6:/obj \
     -v "$PWD/tools/kernel":/cfg:ro -v "$PWD/out/initramfs":/initramfs:ro \
     -v "$PWD/out/osk":/out -e INITRAMFS_CPIO=/initramfs/initramfs.list \
     seestar-kernel-build:gcc6 /cfg/build.sh /src/v2.2.5e /cfg/seestar-s50.config /out
   ```
5. **Make the boot image:** your stock `boot.img` with only the kernel
   replaced.
   ```sh
   (cd tools && python -m freestar_recovery.bootimage replace ../out/stock/boot.img \
     ../out/boot-freestar.img --image kernel --data ../out/osk/zImage)
   ```
6. **Install it:** copy the root to the scope, then write the boot image to p3
   (checked to be the `boot` partition and read back).
   ```sh
   os/dev/install-dev.sh HOST out/os/root-<version>.sqfs --flash-boot out/boot-freestar.img
   ```
   The scope still boots stock until you choose otherwise.
7. **Try one boot.** If anything goes wrong, the next power-up boots stock.
   ```sh
   ssh pi@HOST 'mkdir -p ~/freestar && touch ~/freestar/boot-freestar && sync && sudo reboot'
   ssh pi@HOST freestar status     # after about a minute: tries 0 means it confirmed
   ```
8. **Boot Freestar by default:**
   `ssh pi@HOST touch /home/pi/freestar/enabled`.

**Afterwards:**
- **Update:** build a signed release
  ([`os/README.md`](os/README.md#updates-and-rollback-p3)), copy it to
  `/home/pi/` on the scope, and run `sudo freestar install <file>`. A
  release that never confirms rolls back on its own after two boots.
- **Go back one release:** `sudo freestar rollback`.
- **Back to stock:** `sudo freestar stock`. That stops Freestar booting. To
  restore the stock kernel too:
  `os/dev/install-dev.sh HOST - --flash-boot out/stock/boot.img`.
- **If the scope won't come up:** power-cycle it. With Freestar enabled, it
  falls back after two failed boots (to the previous release, or to stock),
  so power-cycle it twice more if needed. If it still won't, use the USB
  recovery you rehearsed in the backup guide.

### Try a prebuilt build

**Tried on one scope** that already ran Freestar ([what was seen](docs/validation/prebuilt-image-on-unit.md)), not yet as a first install.

A [release named `build-…`](https://github.com/bguthro/freestar/releases) holds the root image, the kernel and their checksums (and source archives you don't need). You need no
Docker and build nothing. You still need everything a scope needs: the [backup](docs/guides/backup.md) with its rehearsed recovery, SSH access as
`pi`, and Python 3.11 or newer.

1. Clone this repository and check out the commit the release names (the scripts below come from it).
2. Download the root image, the kernel and `SHA256SUMS` into one folder and check them there: `shasum -a 256 -c SHA256SUMS`.
3. Below, `DOWNLOADS` is that folder's full path. Unpack your own scope's boot image from the backup (step 1 above), then put the downloaded kernel into it:
   ```sh
   (cd tools && python3 -m freestar_recovery.bootimage replace ../out/stock/boot.img \
     ../out/boot-freestar.img --image kernel --data DOWNLOADS/zImage-<version>)
   ```
4. Install, then follow steps 7 and 8 above:
   ```sh
   os/dev/install-dev.sh HOST DOWNLOADS/root-<version>.sqfs --flash-boot out/boot-freestar.img
   ```

These images accept signed updates only from this repository's owner, so you cannot sign your own. **To move to a newer build, go back to stock
first:** run `sudo freestar stock` on the scope, wait for stock to boot, then do steps 1 to 4 again with the new release, and steps 7 and 8
above. `install-dev.sh` is only for a scope running stock software; under Freestar it reports success and installs nothing. There is no
rollback to the previous build this way, only the fall back to stock.

## Principles

- **Parity first, features later** — reproduce the stock device's behavior (measured against the clean-room [`seestar-spec`](https://github.com/)) before adding anything new.
- **Clean-room** — shipped code is written from the specification and from GPL driver source, never from decompiled proprietary binaries.
- **Never brick it** — every transition is reversible, with a proven recovery path back to a known-good state.

## Disclaimer and warning

> **Read this before you install anything.**

### No warranty

Freestar is provided **"as is", without warranty of any kind**, express or
implied, including the implied warranties of merchantability and fitness for
a particular purpose. It is experimental software, tested so far on a single
S50. **You use it entirely at your own risk.**

### It can brick your scope

Freestar writes to your telescope's internal storage. It is designed so that
every step can be undone: stock stays installed, a failing release rolls back
on its own, and the [backup guide](docs/guides/backup.md) proves a USB
recovery path before you start. That design reduces the risk; it does not
remove it. A mistake can leave the scope **unable to boot ("bricked")**, and
recovery is **not guaranteed**. Mistakes that can do this include:

- installing without a complete, checked backup of *this* scope, or without
  rehearsing the USB recovery;
- writing a boot image made from another unit's `boot.img`, or one that
  doesn't match your firmware;
- losing power, or disconnecting, while `boot` (p3) is being written;
- running commands from this repository other than as documented, or editing
  them;
- accepting a ZWO firmware update while Freestar is installed.

Freestar never writes the bootloader partition or the chip's one-time
programmable fuses. Those are the parts USB recovery depends on.

### Warranty with ZWO

Modifying your scope's software **may void the manufacturer's warranty**. ZWO
may refuse to service or repair a scope that has run Freestar, even after you
return it to stock.

### Assumption of risk and limitation of liability

By downloading, building, installing or running Freestar, **you accept full
responsibility for the outcome**: damage to your telescope, loss of data, loss
of use, a voided warranty, and any repair costs. **The authors and
contributors are not liable for any direct, indirect, incidental, special or
consequential damages** arising from the use or misuse of this software,
whether or not those damages were foreseeable.

### Not affiliated with ZWO

This project is independent and not affiliated with, endorsed by, or supported by ZWO. "Seestar" and "ZWO" are trademarks of their owners, used only to identify what is described.

## License

- **Kernel code: GPL-2.0-only**
  ([`LICENSES/GPL-2.0-only.txt`](LICENSES/GPL-2.0-only.txt)). This covers
  everything under [`drivers/`](drivers/) (open kernel drivers, some built from
  GPL Linux sources) and [`tools/kernel/`](tools/kernel/) (the kernel
  configuration and build). The Linux kernel is GPL-2.0-only, so this code
  must be too.
- **Everything else: GPL-3.0-or-later** ([`LICENSE`](LICENSE)). This covers the
  OS image build, the initramfs, the update and rollback tools, the backup and
  recovery tools, and the documentation.

Source files say which applies in their `SPDX-License-Identifier` line; a file
without one follows the directory rule above. New files take the license of
the directory they are in.

The Freestar images also contain other people's software (the Linux kernel,
BusyBox, Debian packages), each under its own license.

### Source code of what an image contains

A release is named after the commit it was built from (`0.3.1-503-gfc1fe4d` is commit `fc1fe4d`). For that commit:

- **Freestar's own code** is this repository. The Rust crates compiled into the daemons are those in each `daemons/*/Cargo.lock`.
- **Debian packages**, among them the H.264 encoder [x264](https://www.videolan.org/developers/x264.html) (`libx264-164`,
  GPL-2.0-or-later) that `freestar-viewd` links to, and BusyBox: unmodified, from
  [snapshot.debian.org](https://snapshot.debian.org/) at the date `SNAPSHOT` in [`os/build.conf`](os/build.conf), for the packages in
  [`os/packages.txt`](os/packages.txt) and what they depend on. An image lists the exact versions in `/var/lib/dpkg/status`; `apt-get source
  <package>=<version>` against that snapshot fetches the source.
- **The kernel and its modules** are built by the scripts in [`tools/kernel/`](tools/kernel/), which name each upstream repository and the
  tag or commit used; the patches are in the same folder.

