# M2 Kernel Boot Probe Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Boot the S50 on a kernel *we* built from public source (Firefly
`rv1126_rv1109/linux_release_v2.2.5e`), keeping ZWO's DTB, `resource` and
loadable modules. Record how far it gets, then return to stock.

**Architecture:** A reproducible Docker build of the v2.2.5e kernel with
period-correct Linaro GCC 6.3.1, configured from `rv1126_defconfig` and moved
toward the stock config by comparing built-in drivers and symbols. The
`bootimage` tool gains a whole-image replace, so our `zImage` can go into a copy
of the stock `boot.img`. Boot evidence is logged to the writable `/home`
partition, so it can be read even if the network does not come up. Flashing and
recovery reuse the proven SSH/USB-Maskrom restore path from the secure-boot test.

**Tech Stack:** Docker (x86_64 Linux build container), Linaro GCC
6.3-2017.05 `arm-linux-gnueabihf`, Python ≥3.11 standard library + pytest
(`tools/freestar_recovery`), `rkdeveloptool` + the RV1126 loader (fallback).

**Spec:** `docs/validation/kernel-source.md` (base tree, module and vermagic
facts) and `docs/validation/secure-boot.md` (`boot.img` layout, test method);
design doc `docs/superpowers/specs/2026-11-13-freestar-design.md` M2.

## Global Constraints

- Base tree: `https://gitlab.com/firefly-linux/kernel.git`, tag `rv1126_rv1109/linux_release_v2.2.5e`, shallow clone. Record the commit SHA in the build log.
- Toolchain: `gcc-linaro-6.3.1-2017.05-x86_64_arm-linux-gnueabihf` (same compiler family as stock: "Linaro GCC 6.3-2017.05").
- The built kernel must report `uname -r` = `4.19.111` exactly (no `LOCALVERSION`, `CONFIG_LOCALVERSION_AUTO=n`). Its vermagic must be `4.19.111 SMP preempt mod_unload ARMv7 p2v8`, with `CONFIG_MODVERSIONS=n`. `rc.local` loads `/lib/modules/$(uname -r)/…`.
- Identify our build: `KBUILD_BUILD_USER=freestar`, `KBUILD_BUILD_HOST=build`, so `uname -v`/`/proc/version` show it is ours.
- Write only the `boot` partition: p3, PARTUUID `43784a32-a03d-4ade-92c6-ede64ff9b794`, 67,108,864 bytes. Never `uboot` (p1). Never write OTP/efuse.
- Stock `boot.img` sha256 `b61262ba5b910857889b9081378fca3209e330289b815a76213f84489e11dc8c`, taken from the NAS bundle `/volume1/bguthro/Seestar/backup-2026-11-14/seestar-bk-ssh-20261114.tar.zst` (stream over `ssh bguthro@nas`; the NAS has no zstd).
- Work directory `~/seestar-kernel-probe/` (not committed: it holds ZWO binaries). Build scripts and tests are committed under `tools/kernel/`.
- The user explicitly approves the flash step before it runs. Commit and push directly to `main`.
- Run the CLIs from `tools/`: `python -m freestar_recovery.bootimage …`, and `python3 -c "import sys; from freestar_recovery.cli import restore_main; sys.exit(restore_main(sys.argv[1:]))" …`.

## Review Focus

- The replacement kernel is larger than the stock slot (0x65f378 B at 0x1b400, with `resource` right after at 0x67a800): `replace_image` must move later payloads and update their `data-position`, not overwrite `resource`.
- The resulting FIT plus payloads exceed the 64 MiB partition: refuse.
- The stock kernel payload is not a `zImage` (for example a raw `Image` with a different load/entry): check the magic before swapping, and keep the FIT `load`/`entry` unchanged only if the formats match.
- No network after boot (WiFi is the `bcmdhd` module). This must be distinguishable from "did not boot", via the boot log on `/home`.
- Leftover boot-log hook: it must be removed in the restore task, and the restore task must confirm `asiair.sh` is byte-identical to its pre-probe copy.

---

### Task 1: `replace_image` in the `bootimage` module

**Files:**
- Modify: `tools/freestar_recovery/bootimage.py`
- Modify: `tools/tests/test_bootimage.py`

**Interfaces:**
- Consumes: `fit_images`, `verify_boot_image` (existing).
- Produces: `replace_image(img: bytes, name: str, data: bytes, *, total_size: int | None = None) -> bytes`. It replaces the named image's payload, re-lays-out later payloads at 512-byte alignment in their original order, and rewrites the `data-size`, `data-position` (4-byte, in place) and sha256 of every moved or changed image. The output is padded with zeros to `total_size` when given, and `ValueError` is raised if it would exceed it. CLI: `python -m freestar_recovery.bootimage replace IN OUT --image kernel --data FILE [--total-size N]`.

- [ ] **Step 1: Write the failing tests:**
  - `test_replace_same_size`: verifies; only the kernel bytes and its hash change.
  - `test_replace_larger_moves_following_images`: kernel +5000 B → `verify_boot_image(out) == []`; the `resource` payload is byte-identical at its new position; positions are 512-aligned.
  - `test_replace_smaller`: verifies; later images move down.
  - `test_replace_unknown_image`: `ValueError` matching `"no image"`.
  - `test_replace_exceeds_total_size`: `ValueError` matching `"exceeds"`.
  - `test_replace_pads_to_total_size`: `len(out) == total_size`.
  - `test_cli_replace`.
- [ ] **Step 2: Run them; they fail.** `cd tools && pytest -q tests/test_bootimage.py` → `ImportError`/failures.
- [ ] **Step 3: Implement.** Verify the input first (else `"does not verify"`). The header FDT is never re-serialised: the sizes, positions and hashes are fixed-width properties. Payloads are copied into a new buffer starting at the original first `data-position`.
- [ ] **Step 4: Run them; they pass. Full suite passes.** `cd tools && pytest -q`.
- [ ] **Step 5: Commit** `feat(boot): replace a FIT image payload, re-laying out the rest`.

### Task 2: Reproducible kernel build container

**Files:**
- Create: `tools/kernel/Dockerfile` (Ubuntu 20.04 x86_64; packages `bc bison flex libssl-dev make gcc python2 lzop u-boot-tools device-tree-compiler xz-utils ca-certificates curl git`; Linaro 6.3.1 toolchain downloaded by URL with its sha256 pinned in the Dockerfile).
- Create: `tools/kernel/build.sh`. Arguments: source dir, config file, out dir. It runs `make ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- olddefconfig zImage modules` with the Global Constraints' `KBUILD_BUILD_*`. Outputs: `zImage`, `System.map`, `.config`, `modules.builtin`, `include/config/kernel.release`, and `build-info.txt` (tree SHA, toolchain version, date).
- Create: `tools/kernel/README.md` (how to build; Docker Desktop must be running).

- [ ] **Step 1: Build the image.** `docker build -t seestar-kernel-build tools/kernel` → success. `docker run --rm seestar-kernel-build arm-linux-gnueabihf-gcc --version` shows `6.3.1 20170404`.
- [ ] **Step 2: Fetch the tree.** `git clone --depth 1 --branch rv1126_rv1109/linux_release_v2.2.5e https://gitlab.com/firefly-linux/kernel.git ~/seestar-kernel-probe/src`. Check that `make kernelversion` prints `4.19.111`.
- [ ] **Step 3: Build `rv1126_defconfig` unmodified** as a smoke test. `zImage` exists, and `kernel.release` = `4.19.111` (if a `+` or a git suffix appears, set `LOCALVERSION_AUTO=n` and an empty `LOCALVERSION`, and record that).
- [ ] **Step 4: Commit** `build(kernel): reproducible RV1126 4.19.111 build container`.

### Task 3: Config reconstruction tool and target config

**Files:**
- Create: `tools/kernel/configdiff.py`. `compare(stock_builtin: set[str], ours_builtin: set[str], stock_syms: set[str], ours_syms: set[str]) -> Report` (missing/extra built-ins, missing/extra symbols, with noise filtered: symbols starting `__ksymtab`, `__kstrtab`, `__crc_`, `.L`). CLI: `python -m tools.kernel.configdiff --stock-builtin F --stock-kallsyms F --ours-builtin F --ours-map System.map`.
- Create: `tools/kernel/tests/test_configdiff.py`.
- Create: `tools/kernel/seestar-s50.config` (the target config, committed).

- [ ] **Step 1: Failing tests:**
  - `test_builtin_diff`: missing and extra sets are reported.
  - `test_symbol_diff_ignores_noise`.
  - `test_kallsyms_parsing`: `c0008000 T stext` lines, with module symbols `[mod]` excluded.
  - `test_system_map_parsing`.
- [ ] **Step 2: Run them; they fail. Step 3: Implement. Step 4: Run them; they pass.**
- [ ] **Step 5: Capture the stock inputs** (read-only): `ssh pi@seestar.local 'cat /lib/modules/4.19.111/modules.builtin; sudo cat /proc/kallsyms'` → `~/seestar-kernel-probe/stock/`.
- [ ] **Step 6: Iterate the config.** Start from `rv1126_defconfig`. Adjust until `configdiff` reports no missing built-ins. For missing symbols, enable the subsystem that provides them, or record in `tools/kernel/README.md` why not. Required regardless: `MODVERSIONS=n`, `PREEMPT=y`, `SMP=y`, and the Global Constraints' version settings. Commit `seestar-s50.config` with the final report summary in the commit message.
- [ ] **Step 7: Commit** `build(kernel): config reconstruction against the stock kernel`.

### Task 4: Build the probe `boot.img`

**Files:** none committed; produces `~/seestar-kernel-probe/boot-ours.img` + `.sha256` and `~/seestar-kernel-probe/stock-bundle/{manifest.json,boot.img}`.

- [ ] **Step 1: Fetch the stock bundle files** (as in the secure-boot plan, Task 2 Step 1) and check the sha256 against the Global Constraints.
- [ ] **Step 2: Check the format.** Extract the stock `kernel` payload with `fit_images`. If bytes 0x24..0x27 are `18 28 6f 01` (`zImage` magic, little-endian `0x016f2818`), use our `zImage`; otherwise stop and record the format (and the plan must be revised). Also record the FIT `kernel` node's `load`/`entry`.
- [ ] **Step 3: Replace.** `bootimage replace stock-bundle/boot.img boot-ours.img --image kernel --data zImage --total-size 67108864`, then `bootimage verify boot-ours.img` → OK. Confirm the `fdt` and `resource` payloads are byte-identical to stock (compare with `fit_images` offsets).

### Task 5: Boot-evidence hook and pre-flight (device; read-only except the hook)

- [ ] **Step 1: Pre-flight.**
  - Save `cat /proc/version` and `lsmod`.
  - p3 sha256 = stock.
  - `rkdeveloptool -v`; the loader sha256 is OK.
  - `sha256sum /home/pi/ASIAIR/asiair.sh` → save it.
  - Confirm `asiair.sh` runs at boot (find its caller: `grep -rl asiair.sh /etc /lib/systemd /home/pi/ASIAIR`), and record the caller.
- [ ] **Step 2: Install the hook** (the user approves it with the flash). Back up `asiair.sh` to `/home/pi/asiair.sh.probe-orig`. Insert after the shebang:
  `mkdir -p /home/pi/bootprobe; { date; cat /proc/version; cat /proc/cmdline; lsmod; dmesg; } > /home/pi/bootprobe/$(cat /proc/sys/kernel/random/boot_id).log 2>&1; sync`
  Reboot once on stock and confirm a log appears, recording the stock baseline.

### Task 6: Flash, boot, observe

- [ ] **Step 1: Flash** (after explicit user approval): `dd` `boot-ours.img` → p3 over SSH, then check the read-back sha256.
- [ ] **Step 2: Reboot and wait up to 3 min for SSH. Classify:**
  - **A, full boot:** SSH works. `/proc/version` shows `freestar@build`, `uname -r` = `4.19.111`. Compare `lsmod` with the stock baseline, and check `dmesg` for module load errors (`disagrees about version`, `Unknown symbol`, `Invalid module format`). Check the camera nodes exist: `ls /dev/video*`, `media-ctl -p` if present.
  - **B, booted, no network:** no SSH. Restore stock `boot` over USB Maskrom (`freestar-restore --targets boot --via usb --offline --i-understand-foreign-device --yes --loader ~/seestar-loader/rv1126_loader_v1.16.111.bin`). Boot stock and read `/home/pi/bootprobe/*.log` for our boot: `/proc/version`, `lsmod`, `dmesg`.
  - **C, no boot:** USB restore as in B. There is no new log in `/home/pi/bootprobe/`, so the kernel never reached userspace. Without a serial console, the failure point is not observable: record that, and treat it as the trigger for serial-console work.

### Task 7: Return to stock and record

- [ ] **Step 1: Restore** (A: over SSH). p3 sha256 = stock. Restore `asiair.sh` from `/home/pi/asiair.sh.probe-orig`; its sha256 = the saved value. Delete the backup copy. Keep `/home/pi/bootprobe/` until the docs are written, then delete it.
- [ ] **Step 2: Reboot.** `/proc/version` matches the pre-flight copy.
- [ ] **Step 3: Docs.** In `docs/validation/kernel-source.md`, add a dated "boot probe" section: the outcome A/B/C, the build-info, the configdiff summary, and module load results, with the current status updated. Update the design doc M2 line. Commit and push: `docs(kernel): boot probe of a from-source 4.19.111 kernel`.
- [ ] **Step 4: Clean up** `~/seestar-kernel-probe/` (keep `src/` only if the user wants it).
