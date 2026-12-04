# SeestarOS userspace: base OS, the stock-daemon world, and image updates

Design, 2026-12-04. Extends
[`2026-11-13-seestar-os-design.md`](2026-11-13-seestar-os-design.md) (the
project design, "the main design" below). It settles that document's §10
items "build system for the OS image" and "packaging/installer format".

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
bits on disk. That covers both the first install from stock and every later
release.

## 2. Goals, non-goals, anti-goals

**Goals**

- **U1:** a Debian-based root image, built reproducibly from a script in
  this repo, for armhf now and arm64 later (main design D8/G7).
- **U2:** ZWO's daemons (`zwoair_imager`, `zwoair_guider`,
  `zwoair_file_server`, `zwoair_updater`, `air_ble`, and the scripts around
  them) run on our kernel and our image, unchanged and as they do on stock.
  Stock app and `seestar_alp` clients can't tell the difference.
- **U3:** releases install through ZWO's OTA channel (ports 4350/4361),
  first install included. No case opening, no PC-side flashing.
- **U4:** `apt` works on the device for experimenting. Changes made that
  way live on a writable layer that an update resets.
- **U5:** a ZWO release extracted from the app can still be installed, but
  only when an owner deliberately allows it (§7.4).

**Non-goals (for now)**

- Replacing ZWO's daemons. That's the M1/M3 workstream, and this design
  only has to make room for it.
- A/B root slots with automatic rollback (§3).
- Other models. The design must not block arm64 (D8), but only the S50 is
  built and validated now.

**Anti-goals: these make it a failure even if it works**

- **Writing U-Boot (`uboot`, p1) or OTP/efuse, ever, by any path.** That
  includes a ZWO package's `updateEngine` step.
- **A genuine ZWO update silently overwriting a SeestarOS scope** (main
  design A3).
- **ZWO binaries in images we build or publish.** The stock-daemon world is
  taken from the owner's own unit (§6.2), never redistributed.
- **Losing the owner's data or calibration:** `/home/pi` (p5) and the
  `seestar` partition (p8), which holds the images.
- **Breaking the proven Maskrom recovery floor** (main design §3.5): every
  step must stay recoverable by restoring partitions over USB-C.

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
- **Partitions:**

  | partition | size | contents |
  |---|---|---|
  | p1 `uboot` | 4 MB | never written |
  | p2 `misc` | 4 MB | |
  | p3 `boot` | 64 MB | FIT image |
  | p4 `recovery` | 32 MB | no usable recovery system found |
  | p5 `pi` | 512 MB | ext4, `/home/pi`, 45% used |
  | p6 `rootfs` | 5 GB | |
  | p7 `swap` | 2 GB | |
  | p8 `seestar` | 50.7 GB | exFAT, images, mounted at `/boot/Image` |

  There is no second root slot (main design §3.2), and stock `rc.local`
  reformats p5, p7 and p8 if their formats change (main design §3.6).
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
- **The kernel side:**
  - Our 4.19.111 kernel boots from p3 (M2).
  - Open GPL drivers exist for `eaf`, `pwm_gpio`, `pwrled_gpio`,
    `zwo-beeper`, `imx462`, `video_rkcif` and `ak09915`.
  - `bcmdhd` (Wi-Fi) and `galcore` (NPU) remain vendor binaries
    (main design D6).

## 4. Approaches considered

| | Approach | Trade-off | Outcome |
|---|---|---|---|
| **A** | **Current Debian stable (13), built as an image, with ZWO's daemons in a Debian 10 "stock world" beside it** | `apt` for experiments; one toolchain for armhf and arm64; the stock world is deleted when the open daemons land. The image is bigger, and byte-reproducibility takes work. | **Chosen** (owner, 2026-12-04) |
| B | Debian 10 itself as the base, daemons native | Closest to stock and the fastest first boot. But Debian 10 gets no security fixes, so the move off it is only postponed. | Rejected |
| C | Buildroot, Yocto or Alpine host, plus the same Debian 10 world | Smallest and most reproducible. But Buildroot has no package manager (fails U4), Yocto needs our own package feed, Alpine is musl, and each means two distros to maintain. | Rejected |

Updates were also weighed. Rockchip's recovery partition is 32 MB, and no
working recovery system was found in it. The swap partition is 2 GB, too
small to be a second slot for a 5 GB root, and stock `rc.local` would
reformat it. So: **single slot, staged image, flashed by our initramfs**
(§7.2). The owner chose to keep ZWO's update channel.

## 5. The system at a glance

```
p3 boot     our kernel + DTB + initramfs (flashes staged images, §7.2)
p6 rootfs   SeestarOS root: Debian 13 armhf, mounted read-only
            + overlay (writable layer, reset on update), §5.2
p5 /home/pi ZWO's /home/pi/ASIAIR, config, calibration (unchanged, shared)
p8 seestar  exFAT, mounted at /boot/Image as on stock. Also holds:
              seestar-os/stock-world.img   the Debian 10 world (ext4 image file)
              seestar-os/overlay.img       the writable layer (ext4 image file)
              seestar-os/staged/           update images waiting to be flashed
              seestar-os/stock-backup/     stock p3 + p6 taken at first install
p7 swap     unchanged
p1, p2, p4  untouched
```

### 5.1 The SeestarOS root

- **Base:** Debian 13 (trixie), armhf, built with `mmdebstrap` from a
  pinned snapshot (`snapshot.debian.org`) for reproducibility. A package
  list and overlay files live in this repo.
- **Init:** systemd.
  - Debian 13's systemd on our 4.19 kernel is a **must-verify risk** (§9).
  - If it fails, fall back to an older systemd built for trixie, or to
    Debian 12. That's the builder's call, recorded as a ruling.
- **Kernel modules:** our kernel's tree, the open drivers from
  `drivers/zwo/`, and the vendor `bcmdhd`/`galcore` binaries, loaded by a
  systemd unit that replaces stock `rc.local`'s `insmod` lines.
  - The camera-stack parameters (`clr_unready_dev`, `compact_test`) and
    the NAT rule move to units too.
  - **No self-heal reformatting** of p5/p7/p8.
- **What the host provides for the stock world** (§6.3): `wpa_supplicant`,
  `hostapd`, `dnsmasq`, `avahi`, `dhcpcd` (or its equivalent),
  `iptables`, `ntp`, `ssh`, `sudo`. Config paths stay where ZWO's scripts
  expect them (`/home/pi/wpa_supplicant.conf`, `/home/pi/AP_*.conf`, …).
- **SSH and users:** user `pi`, as on stock, keeping the owner's
  `authorized_keys` from p5.

### 5.2 The writable layer (U4)

- The root image is mounted read-only. An overlayfs upper layer sits on an
  ext4 image file on p8 (`overlay.img`), so `apt install` and other edits
  persist across reboots.
- An update **discards and recreates** `overlay.img`.
- `/home/pi` (p5) and p8 are never reset by an update.
- This is my call: p5 at 512 MB is too small to hold an overlay, and p8 is
  exFAT, so it can't host overlayfs directly. Hence an image file.

## 6. The stock world (ZWO's daemons, phase 1)

### 6.1 What it is

The stock world is a Debian 10 root, run as a **chroot that shares the
host's namespaces**: network, PID, `/dev`, `/sys`, `/proc`, `/run`. Its
`/home/pi` is a bind mount of the real p5.

It's a chroot, not an isolated container, because ZWO's daemons drive host
networking, hardware nodes and host systemd services (§3). The isolation
that matters is narrow, and §6.4 sets it out.

### 6.2 Where it comes from: the owner's own unit

At first install, the initramfs copies the unit's own stock p6 into
`p8:/seestar-os/stock-world.img` before overwriting p6 (§7.3).

- **No ZWO binary is ever in an image we build or publish** (anti-goal).
- The stock world is exactly the Debian 10 the daemons were installed
  into, with every library at the right version.
- The same copy, plus stock p3, sits in `stock-backup/` for override mode 2
  (§7.4).

The 5 GB raw copy is acceptable on a 50 GB p8 (61 MB used today). Copying
only the used blocks (`e2image`) or shrinking it is the builder's call.

### 6.3 How it starts

A systemd unit on the host:
1. loop-mounts `stock-world.img`;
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
  excludes `mmcblk0*`, `mmcblk0boot*`, and anything else that reaches p1–p8
  as a raw device. A ZWO package can't then run `updateEngine`, or `dd` a
  partition, from inside.
- **OTP/efuse nodes**, whatever form the kernel exposes them in.
- **`/lib/modules` of the host.** A ZWO package that copies `.ko` files
  writes into the stock world's own `/lib/modules`, which the host ignores.

## 7. Updates

### 7.1 Package format

A SeestarOS release is an `iscope` package in ZWO's format: a bzip2 tar
plus a 128-byte trailer, uploaded as `….sign` by `install_firmware.py` or
the app. The tar holds:

- `update_package.sh`: our installer;
- `manifest`: version, target model and architecture, and the sha256 of
  every payload file;
- `manifest.sig`: **an Ed25519 signature by the SeestarOS key** over
  `manifest`. This is my call: the 128-byte RSA-1024/SHA-1 trailer is too
  weak to be the real check for our own releases.
- the payload:
  - `boot.img`: a FIT image, kernel + DTB + initramfs, hashes correct;
  - `rootfs.img.zst`: the compressed root image.

**Size limit:** the upload and its unpacked contents share the 876 MB
`/tmp`. So **the compressed root image must stay under about 400 MB**. The
image build fails if it doesn't. The installer streams from `/tmp` to p8
and frees `/tmp` as it goes.

### 7.2 Installing a release (on a SeestarOS scope)

1. `zwoair_updater` (in the stock world) receives the package and runs the
   signature check. The **verification shim** (§7.3) accepts it.
2. `run_update_pack.sh` is **our gate**, not ZWO's script. It:
   - unpacks;
   - verifies `manifest.sig` with the SeestarOS public key, then every
     payload hash;
   - classifies the package as a SeestarOS release;
   - hands it to the host installer.
   The gate runs on the host (through a socket or a privileged helper),
   because the stock world can't write partitions.
3. The host installer:
   - copies `rootfs.img.zst` to `p8:/seestar-os/staged/` and checks it;
   - writes `boot.img` to p3, reads it back and compares;
   - sets a staged-update marker on p8;
   - reboots.
4. Our initramfs sees the marker. Before mounting the root, it:
   - decompresses the staged image onto p6, verifies it, and resets
     `overlay.img`;
   - clears the marker last, then deletes the staged files;
   - mounts the root and boots.
5. **Power loss:**
   - Any time before the marker is cleared, the next boot simply repeats
     step 4.
   - If p3 itself is bad, the floor is the Maskrom restore (main design
     §3.5).

p3 is written while the old root is still running, so a new kernel ships
with its own initramfs. The kernel/root pairing is the builder's to keep
consistent; the manifest records both.

### 7.3 First install from stock (owner decision: bootstrap, then our key)

The owner chose this route so that SeestarOS releases are never signed
with ZWO's key, except one small bootstrap package.

1. **The bootstrap package**, signed with the ZWO key from the app, the way
   the existing tooling does it. Installed on stock, it:
   - installs the **verification shim**. `zwoair_updater` resolves
     `openssl` through `PATH`, so the shim (as in `openssl-alwaysverify`)
     answers the updater's `dgst -verify` call. It accepts the trailer of a
     SeestarOS release (which `run_update_pack.sh` then checks for real,
     §7.2) and of a ZWO package (passed on to the real `openssl`
     verification with ZWO's key);
   - installs the **gate** in place of `run_update_pack.sh`;
   - installs the SeestarOS public key.
2. **The first SeestarOS release**, signed with our key and uploaded
   normally. On stock, the gate's installer:
   - writes our `boot.img` to p3;
   - stages the root image on p8;
   - sets a **first-install marker**;
   - reboots.
3. **Our initramfs, first install only:**
   - copies the stock p6 into `stock-world.img`, and p6 and stock p3 into
     `stock-backup/` (stock p3 was saved by the installer before it wrote
     ours);
   - verifies the copies;
   - then flashes p6 as in §7.2.
   - **If the copy can't be made or verified** (for example, not enough
     space on p8), it doesn't touch p6, writes the stock p3 back, and
     boots stock.

How `seestar-restore`, the PC-side backup, and this on-device stock copy
fit together is for the plan to spell out. The PC backup stays the
authoritative one.

### 7.4 Installing a ZWO release: the override (owner decision)

**By default, a SeestarOS scope refuses any ZWO package.**
- The gate logs it and reports it to the client as declined.
- The app sees "up to date" (main design A3).

An owner can allow **one** ZWO package by setting a **one-shot override**,
in the spirit of the boot tests' `arm.sh`:
- It's a flag file on the host: `p5:/home/pi/seestar-os/allow-zwo-update`,
  set over SSH or by a small CLI.
- The next ZWO package consumes it, whether that package succeeds or fails.
- Every use is logged.
- The flag holds the mode. An empty file or `daemons` means mode 1.

| mode | what the ZWO package does |
|---|---|
| **1 `daemons` (default)** | It runs **inside the stock world**. Its `dpkg` of the `asiair` deb and its kernel-module copies land in the stock world (§6.4). Its `updateEngine` and anything else that would write a partition fail, because the stock world has no block devices. Afterwards, the gate puts itself and the shim back (the `asiair` deb owns `run_update_pack.sh`), the stock world restarts, and our kernel and drivers stay. Risk to note per release: a newer imager may expect driver behaviour our open drivers don't have. Validate per release (§9). |
| **2 `stock`** | Back to stock, then the ZWO package. A ZWO package has no full root, so mode 2 first restores the stock p3 and p6 from `stock-backup/` (initramfs, same staged mechanism), boots stock, then installs the ZWO package there normally. **U-Boot (p1) is still never written by us.** A v3.3.1+ ZWO package flashes p1 itself once the scope is stock again. That's the owner's choice, made explicitly when choosing mode 2, and the tool says so before acting. |

## 8. Repository layout (my call, adjustable by the builder)

- `os/`: the image build (`mmdebstrap` config, package lists, overlay
  files, systemd units, initramfs hooks). Run in Docker, as the kernel
  builds are.
- `os/update/`: the gate, the shim, the host installer, the package
  builder (wrapping or vendoring the packer from `seestar-api-research`),
  and the override CLI.
- Tests: host tests for the gate, the shim, package classification, the
  manifest/signature checks, and the initramfs staging logic, all with fake
  block devices. As with the boot loader, written failing first.
- Validation: `docs/validation/userspace.md`, with the same evidence
  labels as the rest of `docs/validation/`.

## 9. Risks and open questions

- **systemd 257 (Debian 13) on kernel 4.19.** Verify early. It decides
  between trixie and bookworm.
- **ZWO's scripts poking the host.** The list in §3 is from a read of
  `network.sh` and the start-up script, not an exhaustive audit. The first
  boot will surface more (paths, `sudo` rules, `/etc` files they edit).
  Each becomes a host-side stand-in, never a patch to ZWO's files.
- **The root image size** against the 400 MB compressed limit (§7.1).
- **First-install time and wear:** copying 5 GB and writing 5 GB in the
  initramfs, with no progress shown except the LED (`pwrled_gpio` can
  flash it).
- **Mode 1 compatibility:** a newer ZWO imager on our kernel and drivers.
- **Bootstrap signing:** the bootstrap package uses ZWO's key from the app.
  Publishing it when the project goes public (main design D5) is the
  owner's decision then.
- **The lost-boot incident** with the open camera drivers
  (`docs/validation/open-drivers.md`) is still unexplained. It doesn't
  block this design, but a SeestarOS image loads the open drivers on every
  boot.

## 10. Left to the builder

- `systemd-nspawn` versus a plain chroot for the stock world (§6.3).
- The exact host-side stand-ins for ZWO's scripts, found on the first boot.
- `e2image`, sparse or shrunk copies for `stock-world.img` and
  `stock-backup/`.
- How the gate reaches the host installer (a socket, a `sudo` helper, a
  watched directory).
- The initramfs implementation (busybox scripts or dracut), and LED
  progress.
- The order of milestones. A sensible one: the image boots by hand-flashing
  → the stock world runs and images through `seestar_alp` → the update path
  → first install from stock → the override.
