# Freestar P2: first boot of a Freestar root, with ZWO's daemons, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** the owner's S50 boots our kernel into a Debian 13 Freestar root.
It is reachable over SSH, runs ZWO's daemons unchanged in a stock world, and
answers `seestar_alp` and the stock app as stock does. The first boots are
armed one at a time, so stock comes back on any failure.

**Architecture (development layout, owner's decision 2026-12-04):**
- **Stock p6 stays bootable and untouched, apart from one new folder,
  `p6:/freestar/`.** It holds `roots/<version>.sqfs`, `current`, and
  `overlay/` (the root's writable layer). The design's final layout
  (reformatted p6, `stock-world.sqfs`) is P4's job.
- **The stock world is stock p6 itself**, bind-mounted read-only, with a
  **tmpfs** overlay upper. Stock already runs with its root read-only, so a
  throwaway upper matches stock. A persistent `stock-world.upper/` is only
  needed for ZWO packages (P5).
- **The initramfs is embedded in our zImage** (`CONFIG_INITRAMFS_SOURCE`).
  That reuses the proven kernel-only `bootimage replace` path to p3, with no
  FIT ramdisk node.
- **Boots stock unless armed.** By default the initramfs boots stock p6
  exactly as the kernel would have (`root=` from the cmdline, read-only). A
  one-shot flag, `/home/pi/freestar/boot-freestar` on p5, makes it try
  Freestar **once**. The flag is deleted and synced **before** the attempt.
  Any failure the initramfs can see falls back to stock at once. A hang
  after `switch_root` is recovered by a power cycle, which boots stock.
- **Network and SSH first.** The Freestar root brings up Wi-Fi (the unit's
  own `bcmdhd` and firmware, taken from stock p6 the same way as `galcore`)
  and SSH before anything else. The camera stack loads from a late unit, so
  a camera hang can't be mistaken for a Freestar bug.

**Tech stack:** POSIX sh plus BusyBox (initramfs); Debian 13 armhf via
`mmdebstrap` in Docker; systemd units; squashfs (zstd); the existing kernel
containers; pytest for the host tests.

**Spec:** `docs/superpowers/specs/2026-12-04-userspace-os-design.md` (§5.1,
§5.2, §6, §9, §10). P2 implements the "image boots by hand-flashing" and
"stock world runs and images through `seestar_alp`" milestones (§10), in the
development layout above.

## The plan series (updated)

| plan | delivers |
|---|---|
| P1 | backup guide, backup marker, loader script (done) |
| **P2 (this)** | a Freestar root boots, armed, from a folder on stock p6; ZWO's daemons run in a stock world; `seestar_alp` parity |
| P3 | release packages, the gate, updates and rollback; `bcmdhd` from source and the Wi-Fi firmware manifest |
| P4 | the bootstrap package and first install from stock (final p6 layout, `stock-world.sqfs`) |
| P5 | the ZWO-package override (modes 1 and 2) |

## Global constraints

- **Never write OTP/efuse. Never write `uboot` (p1).** P2 writes only:
  - **p3**, with our `boot.img`, read back by sha256. The restore is stock
    `boot.img`, sha256 `b61262ba5b910857889b9081378fca3209e330289b815a76213f84489e11dc8c`,
    over SSH, or over USB-C with `freestar-restore` if SSH is gone.
  - **`p6:/freestar/`**, and nothing else on p6.
  - **`/home/pi/freestar/`** on p5 (the flag and the boot log).
- **Owner present and approving** for every flash, every armed boot, and
  every power cycle. Arm one boot at a time; never leave an armed boot
  unattended (`project-camera-stack-unload-hangs`: 1 of 5 armed boots lost
  the network on 2026-12-04).
- **Current reference backup:** NAS `backup-2026-12-04-walk/` (see
  `docs/validation/backup-guide.md`). Restoring the whole of p6 from it is
  the last resort.
- **No ZWO binary is committed or built into an image.** `bcmdhd`, the
  Wi-Fi firmware, `galcore`, ZWO's DTB and the stock world all come from the
  unit at run time. The `boot.img` we flash keeps the unit's own DTB and
  resource (P3 decides how a published image gets its DTB).
- **Clean room (D4):** implementers never read `~/dev/firmware/**`,
  `~/Development/firmware/**`, `drivers_decompiled`, ZWO `.ko` files or REA
  output. **ZWO-written scripts on the unit** (`/etc/rc.local`,
  `/etc/usb_gadgets.sh`, `/home/pi/ASIAIR/**/*.sh`, ZWO's systemd units) are
  read **only in Task 1**, by a researcher. Task 1 writes their behaviour
  (what they call, which paths and services they use) into a note, and later
  tasks cite that note. Debian's own config files on the unit (`sshd`,
  `sudoers`, `hostname`, `fstab`) may be read by anyone.
- **Never patch ZWO's files.** Every difference ZWO's scripts need is a
  stand-in on the host side (spec §9).
- **Never image toward the Sun.** `seestar_alp` acceptance uses no slew
  (seestar:safety).
- No home paths or serial numbers in committed docs. Evidence labels:
  READ / OBSERVED (date) / INFERRED / DOC / unresolved.
- Commit and push directly to `main`. Commit trailer, exactly:
  ```
  Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>
  Claude-Session: https://claude.ai/code/session_01VrJF2bf1Rxr9UmxmVEEKmF
  ```
- Tests: `cd tools && uv run --python 3.13 --with pytest python -m pytest -q`
  (453 pass before P2). New tests for `os/` live in `tools/tests/` with the
  rest, so one command covers everything.

## Review focus

1. **An unarmed boot must always reach stock**, whatever is on p5 or p6. An
   initramfs bug here costs a Maskrom restore of p3.
   *Test:* `test_init_unarmed_boots_stock`, and
   `test_init_every_failure_falls_back_to_stock`, parametrised over: no p5;
   no `/freestar`; no `current`; a missing sqfs; a loop mount failing; an
   overlay mount failing.
2. **The flag is consumed before the attempt.** A Freestar boot that hangs
   must not be retried on the next power-up.
   *Test:* `test_init_consumes_flag_before_mounting_freestar` (the fake
   `mount` records the order of calls; the `rm` and `sync` come first).
3. **The stock world can't reach the eMMC or the OTP.** Its `/dev` excludes
   `mmcblk0*`, `loop*`, `loop-control` and the OTP/efuse nodes named in
   Task 1's note.
   *Test:* `test_stock_dev_excludes_block_and_otp`.
4. **The Freestar host writes nothing on p6 outside `/freestar`.** Stock
   must stay bootable. *Test:* `test_host_mounts_never_write_stock_p6`. Every
   unit and script that mounts p6 is checked: only the `/freestar` subtree
   may be mounted read-write, and the stock world's lower is read-only.
5. **The root image outgrows the update budget** (spec §7.1, about 400 MB).
   *Test:* `test_root_size_gate` (the build fails above 400 MiB).

---

### Task 1: Research note, the stock host contract (researcher, read-only on the unit)

**Files:**
- Create: `docs/research/stock-host-contract.md`

**Interfaces:**
- Produces: the note that Tasks 4 and 6 cite. Every fact is labelled.

- [ ] **Step 1: Collect, read-only, over SSH.**
  - The boot path that starts ZWO's daemons: who calls `zwoair_daemon.sh` /
    `asiair.sh`, from which unit or script, as which user, with what
    environment.
  - What `rc.local` and `usb_gadgets.sh` do, in order: module loads and
    their parameters, the camera parameters (`clr_unready_dev`,
    `compact_test`), mounts (p5, p8 exFAT with its options), the NAT rule,
    the USB gadget.
  - Every host-side thing the daemon scripts touch: `sudo` rules, the
    `systemctl` units they restart (exact names), `wl`, `uap0`, `iptables`,
    the `wpa_supplicant`/`hostapd` config paths, `/etc` files they edit, and
    the remount-to-repair logic.
  - Where `bcmdhd.ko`, `galcore.ko` and the Wi-Fi/BT firmware and nvram
    live on p6, and the firmware path `bcmdhd` is given.
  - The OTP/efuse device nodes (`/dev`, `/sys`).
  - Identity: hostname, `pi`'s uid/gid and groups, SSH host key paths.
  - Enabled systemd units and running services.
- [ ] **Step 2: Write the note.** It covers behaviour and data only: no
  script text beyond single command lines. It ends with a list headed
  "**Stand-ins the Freestar host must provide**". Tasks 4 and 6 work from
  that list.
- [ ] **Step 3: Commit** `docs(research): stock host contract for the Freestar host`.

### Task 2: Kernel: loop, squashfs zstd, systemd's requirements, the embedded initramfs hook

**Files:**
- Modify: `tools/kernel/seestar-s50.config`, `tools/kernel/build.sh`,
  `tools/kernel/README.md`
- Create: `tools/tests/test_kernel_config.py`

**Interfaces:**
- Produces:
  - `build.sh` takes an optional env `INITRAMFS_CPIO=/path/initramfs.cpio`
    and sets `CONFIG_INITRAMFS_SOURCE` to it. Without it the build is
    unchanged.
  - The build also writes `/out/modules/` (`modules_install`,
    `INSTALL_MOD_PATH`), for Task 3's root image.

- [ ] **Step 1: Find systemd's hard requirements.** Read `README` in
  Debian 13's `systemd` source package (`apt-get source systemd` in a
  trixie container, or the matching upstream tag). Copy the **required**
  kernel options and the minimum kernel version into the test as a list,
  with a comment naming the systemd version. Record any "recommended"
  options in the README but don't enable them, except as Step 3 allows.
- [ ] **Step 2: Write the failing test.** `test_kernel_config_for_freestar`
  asserts, from the committed config:
  - `CONFIG_BLK_DEV_LOOP=y` and `CONFIG_SQUASHFS_ZSTD=y`;
  - `CONFIG_OVERLAY_FS=y`, `CONFIG_BLK_DEV_INITRD=y` and `CONFIG_DEVTMPFS=y`;
  - every required option from Step 1 is set;
  - `CONFIG_UEVENT_HELPER_PATH=""`, `CONFIG_FW_LOADER_USER_HELPER` not set,
    `CONFIG_SYSFS_DEPRECATED` not set (or as the README says).

  `test_build_sh_initramfs_hook` asserts that `build.sh` sets
  `CONFIG_INITRAMFS_SOURCE` only when `INITRAMFS_CPIO` is given, and installs
  the modules. Run them and watch them fail.
- [ ] **Step 3: Change the config.** Enable `BLK_DEV_LOOP=y`,
  `SQUASHFS_ZSTD=y`, and whatever Step 1 requires that is missing.
  `MODVERSIONS=n` means the unit's prebuilt `bcmdhd` and `galcore` get no
  check of struct layouts. So any option that changes a kernel structure
  (for example `SECCOMP`, `BLK_CGROUP` or `BPF_SYSCALL`) is added **only if
  systemd requires it**, and gets a ledger `Ruling:` naming it. Task 5 then
  re-proves both modules on stock. Leaf options (loop, squashfs zstd) need
  no ruling.
- [ ] **Step 4: Change `build.sh`** as in Interfaces. Tests pass.
- [ ] **Step 5: Build** in the gcc6 container (README "Build"). Expected:
  `kernel.release` = `4.19.111`; `zImage` and `/out/modules/` exist. Rebuild
  the open drivers (`build-zwo-drivers.sh`) and `exfat.ko` against this
  tree.
- [ ] **Step 6: Commit** `feat(kernel): loop, squashfs zstd and an embedded-initramfs hook for Freestar`.

### Task 3: The Freestar root image

**Files:**
- Create: `os/build.sh`, `os/Dockerfile`, `os/build.conf`, `os/packages.txt`,
  `os/overlay/**`, `os/README.md`
- Create: `tools/tests/test_os_build.py`

**Interfaces:**
- Consumes: `/out/modules/`, the open-driver `.ko` files and `exfat.ko`
  (Task 2).
- Produces: `out/os/root-<version>.sqfs` (zstd) and `.sha256`, plus
  `out/os/busybox` (the static BusyBox from the same snapshot, for Task 4).
  `<version>` is `p2-<UTC date>-<short commit>`.

- [ ] **Step 1: Write the failing tests.**
  - `test_build_conf_pins_snapshot`: `build.conf` has
    `SNAPSHOT=<YYYYMMDDTHHMMSSZ>`, `SUITE=trixie`, `ARCH=armhf`.
  - `test_packages_cover_the_host`: `packages.txt` includes at least
    `systemd systemd-sysv udev openssh-server sudo wpasupplicant hostapd
    iptables avahi-daemon kmod iproute2 apt busybox-static`. Task 1's
    stand-in list may add more; each addition cites the note.
  - `test_root_size_gate`: `os/build.sh`'s `size_gate FILE` exits non-zero
    above 400 MiB (`419430400` bytes). Tested on sparse files.
  - `test_overlay_has_user_pi`: the overlay or the build creates `pi` with
    the uid and gid from Task 1's note, and passwordless `sudo` only if the
    note shows stock has it.
- [ ] **Step 2: Run them and watch them fail.**
- [ ] **Step 3: Write the build.**
  - Docker (Debian trixie, `mmdebstrap`, `qemu-user-static`,
    `squashfs-tools`), run `--privileged`, `mmdebstrap --mode=root
    --architectures=armhf` from
    `https://snapshot.debian.org/archive/debian/$SNAPSHOT/`.
  - `SOURCE_DATE_EPOCH` is the snapshot time.
  - Install the modules from Task 2 under `/lib/modules/4.19.111/`, then run
    `depmod`.
  - Copy in `os/overlay/` (units, scripts and config, from Tasks 4 and 6).
  - `mksquashfs -comp zstd -all-root -mkfs-time $SOURCE_DATE_EPOCH`, then
    `size_gate`.
- [ ] **Step 4: Build it twice, and compare the sha256 values.** If they
  differ, ledger a `Ruling:` with where they differ (`unsquashfs -lls`). Byte
  reproducibility is a P3 item; it doesn't block P2.
- [ ] **Step 5: Tests pass. Commit** `feat(os): Debian 13 armhf Freestar root image build`.

### Task 4: The initramfs, and the host's boot-to-SSH units

**Files:**
- Create: `os/initramfs/init`, `os/initramfs/build.sh`
- Create, under `os/overlay/`:
  - `usr/lib/freestar/stock-identity.sh` with its unit;
  - `usr/lib/freestar/early-modules.sh` with its unit;
  - the mount units for `/home/pi` (p5) and `/boot/Image` (p8 exFAT, with
    stock's options from the note);
  - the `wpa_supplicant` station unit and its config path, as in the note.
- Create: `tools/tests/test_initramfs.py`, `tools/tests/test_host_units.py`

**Interfaces:**
- Consumes: `out/os/busybox` (Task 3); Task 1's note.
- Produces:
  - `out/os/initramfs.cpio`, for `INITRAMFS_CPIO` (Task 2);
  - the boot log `/home/pi/freestar/boot.log`, appended to on every boot,
    with the last 200 lines kept;
  - inside Freestar, p6 mounted at `/run/freestar/stock-p6` **read-only**,
    and `/freestar` alone bind-mounted read-write at
    `/run/freestar/system`;
  - the flag `/home/pi/freestar/boot-freestar`.

`init` finds partitions by `PARTNAME` in `/sys/class/block/*/uevent`
(`rootfs`, `pi`), never by device number. Every command it runs comes from
`PATH`, so the tests can supply fakes (the `test_lib_sh.py` pattern). The
roots it touches take a `$SYSROOT` prefix (default empty).

- [ ] **Step 1: Write the failing initramfs tests.** Use fake `mount`,
  `umount`, `losetup`, `switch_root`, `sync` and `rm`, each logging its
  arguments, plus a fake `/sys/class/block`.
  - `test_init_unarmed_boots_stock`: no flag gives exactly one
    `switch_root` into p6, mounted read-only with the cmdline's
    `rootfstype`, to `/sbin/init`.
  - `test_init_consumes_flag_before_mounting_freestar`: Review focus 2.
  - `test_init_armed_boots_freestar`: the flag plus a valid `/freestar`
    gives:
    1. a loop mount of `roots/$(cat current).sqfs`, read-only;
    2. an overlay with `upperdir=…/freestar/overlay/upper` and
       `workdir=…/freestar/overlay/work`;
    3. p6 moved to `/run/freestar/stock-p6`, read-only;
    4. `switch_root` to `/sbin/init`.
  - `test_init_every_failure_falls_back_to_stock`: Review focus 1, for each
    case listed there. Each failure writes one `FALLBACK <reason>` line to
    the log.
  - `test_init_logs_to_p5`: each boot appends a line with the time, the
    path taken and the root version.
- [ ] **Step 2: Write the failing host-unit tests.**
  - `test_host_mounts_never_write_stock_p6`: Review focus 4, over every
    `.mount`, `.service` and script in `os/overlay`.
  - `test_stock_identity_copies_keys_and_hostname`: the script copies the
    SSH host keys and `/etc/hostname` from `/run/freestar/stock-p6` (fake
    tree), only when they're missing, and keeps their modes.
  - `test_early_modules_loads_wifi_from_stock`: `insmod` of `bcmdhd.ko` from
    the stock path in the note, with the firmware path parameter from the
    note. The camera modules are **not** loaded here.
- [ ] **Step 3: Write `init`, `initramfs/build.sh` (a cpio of `busybox`,
  `init` and the needed directories), and the units.** Tests pass.
- [ ] **Step 4: Assemble the boot image** (not committed):
  1. `os/initramfs/build.sh`;
  2. a kernel build with `INITRAMFS_CPIO`;
  3. `bootimage replace` into a copy of the stock `boot.img` from the
     2026-12-04 bundle;
  4. `bootimage verify`;
  5. check that the `fdt` and `resource` payloads are byte-identical to
     stock.

  Record the sha256.
- [ ] **Step 5: Commit** `feat(os): armed one-shot initramfs and the host's boot-to-SSH units`.

### Task 5: On the unit: the first armed boot (owner present)

**Files:**
- Create: `docs/validation/userspace.md`
- Create: `os/dev/install-dev.sh` (copies a root image to `p6:/freestar/`
  and flashes p3, as below)
- Create: `tools/tests/test_install_dev.py`

- [ ] **Step 1: Write the failing test for `install-dev.sh`.**
  - It refuses unless `df` shows the image plus 100 MiB free on p6.
  - It remounts `/` read-write only around the copy, and read-only again
    after it, even on error (`trap`).
  - It writes only under `/freestar`.
  - It verifies the sha256 on the device.
  - It flashes p3 only when given `--flash-boot IMG`, reads it back, and
    compares sha256.
  - It never touches `mmcblk0` except `p3`.

  Make it pass.
- [ ] **Step 2: Ask the owner** before installing and flashing.
- [ ] **Step 3: Unarmed boot (proves fallback, and re-proves the config
  change).** Install, flash p3, and reboot with **no** flag. Expected,
  OBSERVED, matching the 2026-12-02 probe:
  - SSH is back;
  - `/proc/version` is ours;
  - the same 21 modules are loaded, with no `Unknown symbol` or `Invalid
    module format`;
  - the daemons are running;
  - `boot.log` shows `STOCK`.

  If Task 2 ruled in a struct-changing option, check here that `bcmdhd`
  (Wi-Fi up) and `galcore` (`/dev/galcore` opens) work.
- [ ] **Step 4: Armed boot.** `touch /home/pi/freestar/boot-freestar`, then
  reboot. **Pass:** within 5 minutes, all of:
  - `ssh pi@<host>` works;
  - `cat /etc/debian_version` gives `13.x`;
  - `uname -r` gives `4.19.111`;
  - `date` and `date -d @2000000000` (64-bit `time_t`) both work;
  - `systemctl is-system-running` gives `running` or `degraded`; record
    `systemctl --failed`;
  - `findmnt` shows the overlay root, and `/run/freestar/stock-p6`
    read-only.

  **Fail:** no SSH in 5 minutes. Power-cycle; stock comes back. Read
  `boot.log`, fix, and repeat. After three failures that trace to systemd
  versus the 4.19 kernel, ledger a `Ruling:` and switch `SUITE` to bookworm
  (spec §5.1).
- [ ] **Step 5: Record** both boots in `docs/validation/userspace.md`.
  Commit `docs(validation): first Freestar boot on the S50`.
- [ ] **Step 6: CHECKPOINT.** Stop and report to the owner before Task 6.
  The first boot will reshape the stock-world tasks. Revise Tasks 6 and 7
  from what it showed, with each change ledgered.

### Task 6: The stock world

**Files:**
- Create, under `os/overlay/`:
  - `usr/lib/freestar/stock-world.sh` with `freestar-stock-world.service`;
  - `usr/lib/freestar/camera-modules.sh` with its late unit;
  - the host stand-ins from Task 1's list (each a file under
    `os/overlay/etc/` or a unit, citing the note).
- Create: `tools/tests/test_stock_world.py`

**Interfaces:**
- Consumes: `/run/freestar/stock-p6` (Task 4).
- Produces: the stock world mounted at `/run/freestar/stock-world`, with
  ZWO's daemon path running inside it. The late camera unit is ordered
  after `network-online.target` and `ssh.service`.

- [ ] **Step 1: Write the failing tests.**
  - `test_stock_world_mount_plan`: the lower is `/run/freestar/stock-p6`;
    the upper and work directories are on a tmpfs; the bind mounts are
    `/proc`, `/sys`, `/run`, `/tmp`, `/home/pi`, `/boot/Image`, and the
    filtered `/dev` below.
  - `test_stock_dev_excludes_block_and_otp`: Review focus 3. Build the
    filtered `/dev` from a fake `/dev` tree that contains `mmcblk0`,
    `mmcblk0p1`–`p8`, `mmcblk0boot0`, `loop0`, `loop-control`, the OTP nodes
    from the note, `video0`, `media0`, `ttyFIQ0`, `null`, `galcore` and
    `eaf-misc`. Only the non-storage, non-OTP nodes are copied.
  - `test_stock_world_starts_daemon_path_not_rc_local`: the `chroot` command
    runs the daemon start path from the note, as its user. Nothing runs
    `rc.local`.
  - `test_camera_modules_order`: the open drivers and `rkisp`/`rkispp` load
    in the note's order with its parameters, `galcore` comes from the stock
    path, then the camera parameters are written.
- [ ] **Step 2: Implement.** Tests pass. Build a new root and boot image.
- [ ] **Step 3: Commit** `feat(os): the stock world and the late camera stack`.

### Task 7: On the unit: ZWO's daemons and `seestar_alp` parity (owner present)

- [ ] **Step 1: Install and arm** (the same procedure as Task 5), then boot.
- [ ] **Step 2: Check, OBSERVED.**
  - Inside the stock world, `zwoair_imager`, `zwoair_guider`,
    `zwoair_daemon.sh`, `zwoair_updater` and `zwoair_file_server` are
    running, as on stock.
  - From Debian 10's `systemctl` in the chroot, `systemctl status
    wpa_supplicant.service` reaches the host's systemd.
  - The camera devices and the `media-ctl -p` topology match stock.
- [ ] **Step 3: Iterate on what's missing.** Each problem found in a boot
  log becomes a host stand-in, never a patch to ZWO's files. For each: a
  test where one fits, a commit, and a line in the validation doc. Cap: 5
  armed boots in this step. After that, stop and report to the owner.
- [ ] **Step 4: Parity with the owner.**
  - `seestar_alp` `get_device_state` on Freestar and on stock (an unarmed
    boot): the same fields, with differences explained.
  - The stock app connects and shows a live preview.
  - With the owner's approval, one short exposure or dark frame, **with no
    slew**.
- [ ] **Step 5: End state.** Reboot unarmed (stock). Then restore stock p3,
  `b61262ba…`, read back by sha256, unless the owner asks to keep ours.
  `p6:/freestar/` stays: it's inert under stock.
- [ ] **Step 6: Record** in `docs/validation/userspace.md`, and update
  `os/README.md` with the development procedure. Commit
  `docs(validation): ZWO's daemons on the Freestar root`.

## Not in P2

- `bcmdhd` built from source, and the Wi-Fi/BT firmware manifest: P3.
  P2 loads the unit's own copies, as for `galcore`.
- The final p6 layout, `stock-world.sqfs`, the first install, the p8 README
  and the stock backup: P4.
- Releases, the gate, the shim, rollback and the boot counter: P3. P2's
  one-shot flag is the forerunner of the boot counter.
- A persistent stock-world upper, and ZWO packages: P5.
- Byte-reproducible root images (recorded in Task 3, required in P3).
