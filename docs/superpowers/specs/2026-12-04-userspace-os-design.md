# Freestar userspace: base OS, the stock-daemon world, and image updates

Design, 2026-12-04. Extends
[`2026-11-13-seestar-os-design.md`](2026-11-13-seestar-os-design.md) (the
project design, "the main design" below). It settles that document's §10
items "build system for the OS image" and "packaging/installer format".

**Name.** The project is being renamed from seestar-os to **Freestar**
(owner, 2026-12-04), so it doesn't read as ZWO's. This document uses the new
name. Renaming the repository, paths and tools is a separate step.
Describing Freestar as "an open OS for ZWO Seestar telescopes" is fine.

## 1. Intent

The kernel milestone is done: every ZWO-written module has an open
replacement that matches stock on the unit (`docs/validation/open-drivers.md`).
The next step is our own userspace, **running our kernel, our OS, and ZWO's
daemons unchanged**. Later, the open daemons (main design §4, M1/M3)
replace ZWO's one at a time.

The owner's model for what the OS should feel like (2026-12-04):

- It **updates as one image**.
- People can still **SSH in and install things to experiment**, with a
  package manager.
- **The next release image may wipe those changes.** That's expected, not a
  bug.

Updates reuse **ZWO's own update mechanism**, so ZWO's software puts our
bits on disk, for the first install from stock and for every release
after.

**Who installs it, for now:** the owner and a few developers who have
offered to test (owner, 2026-12-04). They are technical, and each can take
and restore a full backup over USB-C. A public release for ordinary owners
is later, and out of scope here.

## 2. Goals, non-goals, anti-goals

**Goals**

- **U1:** a Debian-based root image, built reproducibly from a script in
  this repo, for armhf now and arm64 later (main design D8/G7).
- **U2:** ZWO's daemons (`zwoair_imager`, `zwoair_guider`,
  `zwoair_file_server`, `zwoair_updater`, `air_ble`, and the scripts around
  them) run on our kernel and our image, unchanged and as they do on stock.
  Stock app and `seestar_alp` clients can't tell the difference.
- **U3:** releases install through ZWO's OTA channel (ports 4350/4361),
  first install included, delivered by `install_firmware.py` or a small
  tool of ours. No case opening, no PC-side partition flashing.
  Repackaging the phone app is out of scope.
- **U4:** `apt` works on the device for experimenting. Changes made that
  way live on a writable layer that an update resets.
- **U5:** a ZWO release extracted from the app can still be installed, but
  only when an owner deliberately allows it (§7.5).
- **U6: the partition table stays exactly as ZWO's** (owner, 2026-12-04):
  same partitions, same sizes, same names, same uses for p5 and p8.
- **U7: a step-by-step backup guide** (owner, 2026-12-04), written so that
  a tester, or the tester's AI agent, can follow it from a stock scope to a
  verified backup with no other help. The tools exist and are proven
  (`tools/README.md`, `docs/validation/backup-recovery-validation.md`), but
  the README is a reference that assumes everything is already set up. The
  guide (`docs/guides/backup.md`, or wherever the plan puts it) covers, in
  order:
  1. what you need: a computer (macOS/Linux; Windows if the tools work
     there, else say so), a USB-C data cable, about 8 GB free (more with
     the images partition);
  2. getting SSH access on a stock scope (`setup_ssh_key.py` from
     seestar-api-research, or whatever replaces it), and checking it;
  3. installing the tools (`seestar-backup`, `seestar-restore`, `zstd`) and
     `rkdeveloptool`;
  4. getting the RV1126 loader file from a public source, pinned by
     sha256 in the guide;
  5. taking the backup over SSH (`--compress`), with the exact command;
  6. checking it (`--verify-only --deep`) and what a good result looks
     like;
  7. keeping a second copy somewhere else, verified by hash;
  8. **rehearsing USB recovery mode** before it's needed: reaching Maskrom
     with the reset button and reading one partition back, so a tester
     knows the floor works on their unit before first install;
  9. what the backup marker is, which first install requires (§7.3), and
     how the backup tool writes it.

  Each step says what you should see, and what to do if you don't. Commands
  are copy-pasteable, with placeholders marked. The guide is tested by
  following it literally on the owner's unit, and its result is recorded in
  `docs/validation/`.

**Non-goals (for now)**

- Replacing ZWO's daemons. That's the M1/M3 workstream, and this design
  only has to make room for it.
- Other models. The design must not block arm64 (D8), but only the S50 is
  built and validated now.
- Making the stock app show "up to date". With ZWO's daemons running, the
  app still sees the stock version and keeps offering ZWO updates. The
  scope declines them cleanly (§7.5). Reporting "up to date" waits for the
  open updater.
- Installs by ordinary owners: no hand-holding installer, and no support
  for every stock firmware version (§7.4).

**Anti-goals: these make it a failure even if it works**

- **Writing U-Boot (`uboot`, p1) or OTP/efuse, ever, by any path.** That
  includes a ZWO package's `updateEngine` step.
- **A genuine ZWO update silently overwriting a Freestar scope** (main
  design A3).
- **ZWO binaries in our source repository or in the images we build or
  publish.** The stock-daemon world is taken from each tester's own unit
  (§6.2).
- **Losing the owner's data or calibration:** `/home/pi` (p5) and the
  images on the `seestar` partition (p8).
- **Breaking the proven Maskrom recovery floor** (main design §3.5): every
  step must stay recoverable by restoring partitions over USB-C.
- **Freestar system files living where a USB-connected PC can write
  them** (§3, p8).

## 3. Facts this design rests on

All OBSERVED on the unit on 2026-12-04 unless marked otherwise.

- **Stock is Debian 10.7 armhf.** 1,110 packages; the root (p6, 5 GB ext4)
  is mounted read-only and 79% full.
- **ZWO's daemons are tightly bound to Debian 10.**
  - `zwoair_imager` alone links about 200 shared libraries at Debian 10
    sonames: OpenCV 3.2, OpenSSL 1.1, ICU 63, GDAL 20, libnova 0.16, GSL 23,
    CFITSIO 7, and more.
  - It also links Rockchip prebuilts in `/lib` (`librkaiq`, `librknn_api`,
    `librknn_runtime`, `libeasymedia`, `librga`, `librockchip_mpp`,
    `librockx`, …), Raspberry Pi libraries from `/opt/vc/lib`, and
    `/usr/local/lib/libgphoto2`.
  - ZWO's own files live on p5, in `/home/pi/ASIAIR` (77 MB: `bin/`, `lib/`
    with onnxruntime and libyuv, `config`). The `asiair` 1.0.0-2775 dpkg
    package owns them.
- **The daemons manage the host.**
  - ZWO's scripts (`zwoair_daemon.sh`, `network.sh`, …) use `sudo`,
    `systemctl restart wpa_supplicant.service`,
    `systemctl stop|start hostapd.service`, Broadcom's `wl` tool, the `uap0`
    AP interface, and `iptables`.
  - They remount the root read-write when they think it needs repair.
  - Stock `rc.local` loads the modules, sets the camera-stack parameters,
    and sets up NAT.
  - Running services: `avahi-daemon`, `cron`, `dhcpcd`, `networking`, `ntp`,
    `rsyslog`, `ssh`, `wpa_supplicant`, and others.
- **Partitions** (main design §3.2):

  | partition | size | contents |
  |---|---|---|
  | p1 `uboot` | 4 MB | never written |
  | p2 `misc` | 4 MB | |
  | p3 `boot` | 64 MB | FIT image |
  | p4 `recovery` | 32 MB | no usable recovery system found |
  | p5 `pi` | 512 MB | ext4, `/home/pi`, 45% used |
  | p6 `rootfs` | 5 GB | ext4 |
  | p7 `swap` | 2 GB | |
  | p8 `seestar` | 50.7 GB | exFAT, mounted at `/boot/Image`, 61 MB used |

  Stock `rc.local` reformats p5, p7 and p8 if their formats change; it
  leaves p6 alone (main design §3.6).
- **p8 is exported over USB, read-write, all the time.** `g_mass_storage`
  is loaded with `file=/dev/mmcblk0p8`, not read-only, removable
  (`/etc/usb_gadgets.sh`; `zwoair_imager` also refers to it). A PC on the
  USB-C port can write to p8 or reformat it while Linux has it mounted.
- **RAM:** 1.75 GB. `/tmp` is a tmpfs of 876 MB.
- **ZWO's OTA path** (seestar-api-research,
  `docs/creating-signed-iscope.md` and
  `docs/firmware/v3.2.0_7.75/zwoair_updater.md`):
  1. **Upload:** a client uploads the `iscope` file to `zwoair_updater`,
     which writes it to `/tmp/zwo/update/`.
  2. **Signature check:**
     - **Signed:** a file named `….sign` is a bzip2 tar followed by a
       128-byte RSA-1024/SHA-1 signature. It's checked by shelling out to
       `openssl dgst -sha1 -verify` against ZWO's public key.
     - **Unsigned:** **the package is not run.**
     - The private key was extracted from the app.
  3. **Unpack and run:** if the check passes, `run_update_pack.sh` unpacks
     the tar in `/tmp/zwo/update/` and runs its `update_package.sh` as root.
  4. **Tooling already exists:** `scripts/extract_iscope.py repack --key`
     and `scripts/install_firmware.py`. The reference packages are
     `iscope-updates/my-update` and `iscope-updates/openssl-alwaysverify`.

  **This corrects the main design §3.6**, which says unsigned firmware is
  accepted. It isn't. Fixing that paragraph is part of this work.
- **ZWO's packages assume stock.** They install the `asiair` deb with dpkg
  and copy kernel modules into `/lib/modules`. From v3.3.1 they also flash
  U-Boot (p1) and `boot` (p3) with `updateEngine`
  (`docs/validation/s50-ota-boot-images.md`).
- **Our kernel** (4.19.111, `tools/kernel/seestar-s50.config`) has
  overlayfs, squashfs (xz) and initrd support, but **loop devices are off**
  (`# CONFIG_BLK_DEV_LOOP is not set`) and squashfs zstd is off. Enabling
  both is part of this work.
- **Vendor binaries still in use** (`docs/validation/kernel-source.md`;
  public availability checked 2026-12-04):
  - **`bcmdhd` (Wi-Fi driver, GPL):** the unit runs 101.10.361.29. Public
    source exists: the Rockchip SDK's older 100.10.545.x is already in our
    kernel source volume, and a `bcmdhd.101.10.361.x` tree is published in
    Google's open-source `dhd-driver` mirror. **We can build it from
    source.**
  - **AP6256 Wi-Fi/BT firmware and nvram** (BCM43456: `fw_bcm43456c5_ag*.bin`,
    `nvram_ap6256.txt`, a BT `.hcd`): published by Armbian's firmware
    repository, linux-firmware (`brcmfmac43456-sdio`) and distro packages.
    Whether those match the unit's files byte for byte is unchecked.
  - **`galcore` (NPU driver, MIT/GPL, a Rockchip/Vivante prebuilt):** no
    public download of the RV1126 `galcore_puma` build was found.

## 4. Approaches considered

| | Approach | Trade-off | Outcome |
|---|---|---|---|
| **A** | **Current Debian stable (13), built as an image, with ZWO's daemons in a Debian 10 "stock world" beside it** | `apt` for experiments; one toolchain for armhf and arm64; the stock world is deleted when the open daemons land. The image is bigger, and byte-reproducibility takes work. | **Chosen** (owner, 2026-12-04) |
| B | Debian 10 itself as the base, daemons native | Closest to stock and the fastest first boot. But Debian 10 gets no security fixes, so the move off it is only postponed. | Rejected |
| C | Buildroot, Yocto or Alpine host, plus the same Debian 10 world | Smallest and most reproducible. But Buildroot has no package manager (fails U4), Yocto needs our own package feed, Alpine is musl, and each means two distros to maintain. | Rejected |

**Where system files live, within ZWO's partition table (U6):**

| | Option | Outcome |
|---|---|---|
| 1 | p6 holds one flashed root; the stock world, the writable layer and staged updates sit on p8 | Rejected: p8 is exported read-write over USB (§3) |
| 2 | Split p8 into a system partition and a smaller exFAT partition | Rejected by the owner: it changes ZWO's partition table |
| **3** | **p6 keeps its name, size and ext4 format, but becomes the Freestar *system* filesystem, holding compressed root images, the stock world and the writable layer as files and directories. p8 keeps only the owner's images and a stock backup.** | **Chosen** (my call, from the owner's "keep ZWO's partition scheme") |

Option 3 also gives atomic updates with one-step rollback inside a single
partition (§7.2).

Rockchip's recovery partition (32 MB, no usable system found) and the swap
partition (2 GB) were rejected as update slots.

## 5. The system at a glance

```
p3 boot     our kernel + DTB + initramfs
p6 rootfs   ext4, the Freestar system filesystem (never exported, never on USB):
              roots/<version>.sqfs   root images: current + previous
              current, previous      which root to boot (one line each)
              stock-world.sqfs       ZWO's Debian 10, taken from this unit
              stock-world.upper/     its writable layer (dpkg, ZWO packages)
              overlay/               the root's writable layer (apt, SSH edits)
              staged/                a release waiting for the next boot
p5 /home/pi unchanged; ZWO's /home/pi/ASIAIR, config, calibration
p8 seestar  exFAT, owner's images, as on stock; plus
              freestar/stock-backup/ compressed stock p3 + p6 from first install
p7 swap     unchanged
p1, p2, p4  untouched
```

### 5.1 The Freestar root

- **Base:** Debian 13 (trixie), armhf, built with `mmdebstrap` from a
  pinned snapshot (`snapshot.debian.org`) for reproducibility. A package
  list and overlay files live in this repo. It's shipped as a squashfs
  image.
- **Init:** systemd.
  - Debian 13's systemd on our 4.19 kernel is a **must-verify risk** (§9).
  - If it fails, fall back to Debian 12 (bookworm). That's the builder's
    call, recorded as a ruling.
- **Boot:** the initramfs mounts p6, reads `current`, and loop-mounts that
  root image read-only, with `overlay/` above it as an overlayfs upper
  layer. It then switches root. p6 itself stays mounted (at
  `/run/freestar/system`, say) for updates.
- **Kernel modules:**
  - **Built from source:** our kernel, the open drivers from
    `drivers/zwo/`, and `bcmdhd` built from public GPL source (§3). Matching
    stock's Wi-Fi behaviour, station and AP, is a validation item.
  - **Wi-Fi/BT firmware:** packaged like linux-firmware. The repo holds only
    a manifest (URL, licence, sha256 of each file). The image build fetches
    the pinned files from public sources. First check that they match the
    unit's files; if they don't, test the public ones.
  - **`galcore`:** no public copy exists, so it's taken from the tester's
    own stock world at boot and loaded if present. Nothing in boot depends
    on it.
  - A systemd unit replaces stock `rc.local`'s `insmod` lines, the
    camera-stack parameters (`clr_unready_dev`, `compact_test`) and the NAT
    rule. **No self-heal reformatting** of p5/p7/p8.
- **What the host provides for the stock world** (§6.3): `wpa_supplicant`,
  `hostapd`, `dnsmasq`, `avahi`, `dhcpcd` (or its equivalent),
  `iptables`, `ntp`, `ssh`, `sudo`, and the USB gadget set-up (p8 export,
  as on stock). Config paths stay where ZWO's scripts expect them
  (`/home/pi/wpa_supplicant.conf`, `/home/pi/AP_*.conf`, …).
- **SSH and users:** user `pi`, as on stock, keeping the owner's
  `authorized_keys` from p5.

### 5.2 The writable layer (U4)

- `p6:/overlay/` is the root's overlayfs upper directory, so `apt install`
  and other edits persist across reboots.
- A new root image starts with an **empty** `overlay/`. The update keeps
  the old one beside the previous root, for rollback only.
- `/home/pi` (p5) and p8 are never reset by an update.

## 6. The stock world (ZWO's daemons, phase 1)

### 6.1 What it is

The stock world is a Debian 10 root, run as a **chroot that shares the
host's namespaces**: network, PID, `/dev`, `/sys`, `/proc`, `/run`. Its
`/home/pi` is a bind mount of the real p5.

It's a chroot, not an isolated container, because ZWO's daemons drive host
networking, hardware nodes and host systemd services (§3). The isolation
that matters is narrow, and §6.4 sets it out.

It's mounted as `stock-world.sqfs`, read-only, with `stock-world.upper/` as
its overlay upper layer. Root image updates leave both alone.

### 6.2 Where it comes from: each tester's own unit

At first install (§7.3), the initramfs builds `stock-world.sqfs` from the
unit's own stock p6, before p6 is reformatted.

- **No ZWO binary is ever in our repo or in an image we build or publish**
  (anti-goal).
- The stock world is exactly the Debian 10 the daemons were installed
  into, with every library at the right version.
- Trimming it to what ZWO's daemons need (its library closure plus the
  tools its scripts call) is allowed, but not required. That's the
  builder's call.

### 6.3 How it starts

A systemd unit on the host:
1. mounts the stock world (squashfs + overlay);
2. bind-mounts `/dev`, `/sys`, `/proc`, `/run`, `/tmp`, p5 at `/home/pi`
   and p8 at `/boot/Image`;
3. runs ZWO's start-up path (`zwoair_daemon.sh` and the daemons it
   launches) inside the chroot.

Host services stand in for whatever ZWO's scripts reach out to. Inside the
chroot, `systemctl` talks to the host's systemd through `/run`, so
`systemctl restart wpa_supplicant.service` restarts the **host's**
`wpa_supplicant` with ZWO's config.

Whether to use `systemd-nspawn` (with host namespaces) or a plain chroot is
left to the builder. The contract is the shared namespaces above.

### 6.4 What the stock world must not reach

- **The eMMC block devices.** The `/dev` bound into the stock world
  excludes `mmcblk0*`, `mmcblk0boot*`, loop control, and anything else that
  reaches p1–p8 as a raw device. A ZWO package can't then run
  `updateEngine`, or `dd` a partition, from inside.
- **OTP/efuse nodes**, whatever form the kernel exposes them in.
- **The host's `/lib/modules` and p6.** A ZWO package that copies `.ko`
  files writes into the stock world's own layer, which the host ignores.
  (`galcore` is read from the stock world's lower, pristine image.)

## 7. Updates

### 7.1 Package format

A Freestar release is an `iscope` package in ZWO's format: a bzip2 tar
plus a 128-byte trailer, uploaded as `….sign`. The tar holds:

- `update_package.sh`: our installer;
- `manifest`: version, target model and architecture, the stock firmware
  versions it may first-install on (§7.4), and the sha256 of every payload
  file;
- `manifest.sig`: **an Ed25519 signature by the Freestar key** over
  `manifest`. This is my call: the 128-byte RSA-1024/SHA-1 trailer is too
  weak to be the real check for our own releases.
- the payload:
  - `boot.img`: a FIT image, kernel + DTB + initramfs, hashes correct;
  - `root.sqfs`: the root image.

**Size limit:** the upload and its unpacked contents share the 876 MB
`/tmp`. So **`root.sqfs` must stay under about 400 MB**. The image build
fails if it doesn't. The installer moves it from `/tmp` to p6 as early as
it can.

### 7.2 Installing a release (on a Freestar scope)

1. `zwoair_updater` (in the stock world) receives the package and runs the
   signature check. The **verification shim** (§7.3) accepts it.
2. `run_update_pack.sh` is **our gate**, not ZWO's script. It:
   - unpacks;
   - verifies `manifest.sig` with the Freestar public key, then every
     payload hash;
   - classifies the package as a Freestar release or a ZWO package;
   - hands it to the host installer.
   The gate runs on the host (through a socket or a privileged helper),
   because the stock world can't write partitions or p6.
3. The host installer:
   - copies `root.sqfs` to `p6:/roots/<version>.sqfs` and checks it;
   - saves the current `boot` (p3) as `p6:/roots/<old>.boot.img`, then
     writes the new `boot.img` to p3 and reads it back;
   - points `previous` at the old root and `current` at the new one, each
     by an atomic rename;
   - moves the old `overlay/` aside and starts a new, empty one;
   - reboots.
4. **Rollback:** the initramfs counts boots of a new root that haven't been
   confirmed. A systemd unit confirms once the stock world is up. After N
   failed boots, the initramfs switches `current` back to `previous` and
   restores the old overlay. Restoring the old kernel to p3 (from its saved
   copy) is part of that. Choosing N is the builder's call.
5. **Power loss:**
   - Every step before the reboot is either atomic or repeatable.
   - A bad p3 (power lost while writing the kernel) is the one gap: the
     floor is the Maskrom restore (main design §3.5). The window is short:
     about 7 MB.
6. Only the current and previous roots are kept; older ones are deleted.

### 7.3 First install from stock (owner decision: bootstrap, then our key)

The owner chose this route so that Freestar releases are never signed with
ZWO's key, except one small bootstrap package.

**Preconditions:** the tester has a full backup made with the PC-side
`seestar-backup`, and can restore over USB-C. The first release's
`update_package.sh` requires a matching backup marker before it acts; the
backup tool writes that marker to p5. The exact form is the builder's
call.

1. **The bootstrap package**, signed with the ZWO key from the app, the way
   the existing tooling does it. Installed on stock, it:
   - installs the **verification shim**. `zwoair_updater` resolves
     `openssl` through `PATH`, so the shim (as in `openssl-alwaysverify`)
     answers the updater's `dgst -verify` call. It accepts the trailer of a
     Freestar release (which the gate then checks for real) and of a ZWO
     package (passed on to the real `openssl` verification with ZWO's key);
   - installs the **gate** in place of `run_update_pack.sh`;
   - installs the Freestar public key;
   - backs up every file it replaces, so all of this can be undone (§7.5,
     mode 2).
2. **The first Freestar release**, signed with our key and uploaded
   normally. On stock, the gate:
   - checks the stock firmware version against the release's allow-list
     (§7.4) and the backup marker;
   - copies the release and the bootstrap's backups to
     `p8:/freestar/first-install/`, and the stock p3 to
     `p8:/freestar/stock-backup/`;
   - writes our `boot.img` to p3;
   - sets a **first-install marker**;
   - reboots.
3. **Our initramfs, first install only.** p6 is untouched until both copies
   are verified. Then:
   1. builds `stock-world.sqfs` from stock p6, on p8, and verifies it;
   2. writes a compressed copy of stock p6 to `p8:/freestar/stock-backup/`
      and verifies it;
   3. reformats p6 (ext4, same partition), then moves into place
      `stock-world.sqfs`, the root image, `current`, and an empty
      `overlay/` and `stock-world.upper/`;
   4. clears the marker last, then boots Freestar.

   - **If a copy can't be made or verified** (for example, not enough
     space), it doesn't touch p6: it writes the stock p3 back from p8 and
     boots stock.
   - **If power fails after the reformat**, the next boot sees the marker
     and finishes the move from the verified copies on p8.

   The p8 copies are working space and an extra safety net. **The PC backup
   stays the authoritative one**, since p8 is reachable over USB.

   **p8 is the owner's own storage, so the owner can delete these files,
   from a PC over USB or through the app.** So:
   - `p8:/freestar/` holds a `README.txt` (plain text, readable on Windows
     and macOS) explaining:
     - what each file is (the stock backup, first-install working files);
     - that Freestar needs the stock backup for "back to stock" (§7.5, mode
       2), and the PC backup is the fallback;
     - that deleting it doesn't affect day-to-day use;
     - how much space it takes.
   - The first install writes the README before any other file there. Each
     boot puts it back if it's missing.
   - A missing or damaged stock backup is a normal state, not an error:
     Freestar keeps running, and mode 2 tells the owner to restore from the
     PC backup instead.
   - The first-install working files are deleted once first install
     finishes. Only the stock backup and the README stay.

### 7.4 Which stock versions first install supports

- The release lists the stock firmware versions it may first-install on.
  The gate refuses anything else and says why.
- The list starts with the owner's 7.75 (app v3.2.0).
- A tester on another version is added once that version has been checked:
  the OTA path and signature check behave the same, and our kernel boots
  under that version's U-Boot. Units on app v3.3.1+ have a newer U-Boot,
  which ZWO's update wrote to p1, and booting our FIT images under it is
  untested (`docs/validation/s50-ota-boot-images.md`).

### 7.5 Installing a ZWO release: the override (owner decision)

**By default, a Freestar scope refuses any ZWO package.**
- The gate logs it and declines it cleanly to the client.
- The app may report a failed update. That's accepted for now (§2).

An owner can allow **one** ZWO package by setting a **one-shot override**,
in the spirit of the boot tests' `arm.sh`:
- It's a flag file on p5 (`/home/pi/freestar/allow-zwo-update`), set over
  SSH or by a small CLI.
- The next ZWO package consumes it, whether that package succeeds or fails.
- Every use is logged.
- The flag holds the mode. An empty file or `daemons` means mode 1.

| mode | what happens |
|---|---|
| **1 `daemons` (default)** | The ZWO package runs **inside the stock world**. Its `dpkg` of the `asiair` deb and its kernel-module copies land in the stock world's writable layer (§6.4). Its `updateEngine` and anything else that would write a partition fail, because the stock world has no block devices. Afterwards, the gate puts itself and the shim back (the `asiair` deb owns `run_update_pack.sh`), the stock world restarts, and our kernel and drivers stay. Risk to note per release: a newer imager may expect driver behaviour our open drivers don't have. Validate per release (§9). |
| **2 `stock`** | **Back to pristine stock.** The initramfs restores stock p3 and p6 from `p8:/freestar/stock-backup/` (verified first; if missing or bad, the tool says to use the PC backup instead). That copy was taken after the bootstrap ran, so the bootstrap's changes are then undone from its own backups (`first-install/`). The ZWO package is **not** installed automatically: the owner uploads it to the now-stock scope, as on any stock unit. **We never write U-Boot (p1).** A v3.3.1+ ZWO package will flash p1 itself once the scope is stock again. That's the owner's choice, and the tool says so before acting. |

**Required outcome of mode 2:** the stock root matches the PC backup's p6
byte for byte, or the tool reports which files differ.

## 8. Repository layout (my call, adjustable by the builder)

- `os/`: the image build (`mmdebstrap` config, package lists, overlay
  files, systemd units, initramfs hooks, the firmware manifest). Run in
  Docker, as the kernel builds are.
- `os/update/`: the gate, the shim, the host installer, the package
  builder (wrapping or vendoring the packer from `seestar-api-research`),
  and the override CLI.
- Kernel: enable `CONFIG_BLK_DEV_LOOP` and `CONFIG_SQUASHFS_ZSTD` in
  `tools/kernel/seestar-s50.config`, and build `bcmdhd` from source.
- Tests: host tests for the gate, the shim, package classification, the
  manifest/signature checks, the `current`/`previous` switch and rollback,
  and the initramfs first-install state machine, all with fake block
  devices. As with the boot loader, written failing first.
- Validation: `docs/validation/userspace.md`, with the same evidence
  labels as the rest of `docs/validation/`.

## 9. Risks and open questions

- **systemd 257 (Debian 13) on kernel 4.19.** Verify early. It decides
  between trixie and bookworm.
- **ZWO's scripts poking the host.** The list in §3 is from a read of
  `network.sh` and the start-up script, not an exhaustive audit. The first
  boot will surface more (paths, `sudo` rules, `/etc` files they edit).
  Each becomes a host-side stand-in, never a patch to ZWO's files.
- **Space on p6 (5 GB):** two roots (≤ 400 MB each), the stock world as
  squashfs (3.7 GB used today, perhaps 1.5 GB compressed, less if
  trimmed), and the writable layers. It should fit. The image build and
  the installer check it.
- **`bcmdhd` from source** versus the unit's 101.10.361.29 binary: Wi-Fi
  station + AP behaviour and stability must match.
- **First-install time:** building the stock-world squashfs and the
  compressed backup on the RV1126 may take a long time, with no progress
  shown except the LED (`pwrled_gpio` can flash it).
- **Mode 1 compatibility:** a newer ZWO imager on our kernel and drivers.
- **Bootstrap signing:** the bootstrap package uses ZWO's key from the app.
  It's shared only with the testers for now. Publishing it later (main
  design D5) is the owner's decision then.
- **The lost-boot incident** with the open camera drivers
  (`docs/validation/open-drivers.md`) is still unexplained. It doesn't
  block this design, but a Freestar image loads the open drivers on every
  boot.

## 10. Left to the builder

- `systemd-nspawn` versus a plain chroot for the stock world (§6.3).
- The exact host-side stand-ins for ZWO's scripts, found on the first boot.
- Trimming the stock world; the compression for its squashfs and for the
  stock backup.
- How the gate reaches the host installer (a socket, a `sudo` helper, a
  watched directory).
- The initramfs implementation (busybox scripts or dracut), LED progress,
  and N for rollback.
- The backup marker's form (§7.3).
- The order of milestones. The backup guide (U7) comes first, because it's
  a precondition for any tester's first install. After it, a sensible
  order: the image boots by hand-flashing
  → the stock world runs and images through `seestar_alp` → updates and
  rollback → first install from stock → the override → a second tester's
  unit.
