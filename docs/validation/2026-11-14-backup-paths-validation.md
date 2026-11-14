# Backup-path validation — 2026-11-14

On-hardware validation of `seestar-backup`'s two acquisition paths against a real
Seestar S50 (`ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)`, armv7l, SAMSUNG
eMMC 122,159,104 sectors / 59,648 MB, SoC chip tag `6211` = RV1126).

## Outcome

| Path | Result |
|---|---|
| **SSH (`dd` over SSH)** | **PASS** — complete, integrity-verified, trustworthy golden backup |
| **USB loader-mode (`--via usb`, `reboot loader`)** | **FAIL** — silently captures `0xCC` fill past 32 MiB and reports success |
| **USB Maskrom (full-device lifeline)** | **UNVERIFIED** — Maskrom not reachable via external buttons on this unit |

Headline: **the SSH path is validated; the `reboot loader` USB path is proven
unsafe (silent truncation at 32 MiB); the Maskrom lifeline could not be exercised
on this hardware.** Three real tool bugs were found and fixed along the way.

## SSH path — PASS

- Bundle: `~/seestar-bk-ssh-20261114` (also copied to
  `/Volumes/bguthro/Seestar/backup-2026-11-14/`).
- `--verify-only` → `OK: all images verified` (on-device SHA-256 re-verified on host).
- 6 system partitions imaged: `uboot, misc, boot, recovery, pi, rootfs` (swap and
  the exFAT data partition correctly excluded).
- Device-unique extracts captured: `device/zwoair_license` (302-byte JSON, the
  per-unit license), `device/home_pi_config.tar`.
- Partition geometry (start_sector / size / partuuid) matches the on-device GPT
  exactly; `backup_gpt.img` contains a valid `EFI PART` secondary-GPT header,
  confirming the `AlternateLBA + 1 - 33` offset formula.

## USB loader-mode path — FAIL (silent 32 MiB truncation)

Entering USB mode via `ssh … reboot loader` lands in the **U-Boot rockusb
loader** (`Vid=0x2207 Pid=0x110b`, "Loader"). On this device that loader can only
read the **first 32 MiB (sector 65536)** of the eMMC. Every read at or past that
sector returns `0xCC` fill — with `rc=0` and a "Read LBA to file (100%)" success
message.

### Evidence (all `rc=0`)

| probe | result |
|---|---|
| `rkdeveloptool rfi` | reports full 122,159,104 sectors — the loader *knows* the size |
| `rl 65535 1` (last sector < 32 MiB) | real data |
| `rl 65536 1` (first sector ≥ 32 MiB) | `0xCC` |
| `rl 163840 1` (single sector at `recovery` start) | `0xCC` |
| `rl 70000 1` | `0xCC` |

A **single-sector** read past the cliff fails, so this is a hard **addressability**
limit, not a transfer-size/chunking issue — chunked reads would not help.

Resulting USB bundle (`~/seestar-bk-usb-20261114`):

| image | device range | content |
|---|---|---|
| `uboot`, `misc` | < 32 MiB | correct (match SSH byte-for-byte) |
| `boot` (16–80 MiB) | straddles 32 MiB | correct for first 16 MiB, then `0xCC` |
| `recovery`, `pi`, `rootfs` | > 32 MiB | **entirely `0xCC`** |

Because the USB path hashes **host-side only** (no on-device digest),
`--verify-only` re-hashes the garbage and **passes**. A restore from this bundle
would write `0xCC` over `rootfs`/`recovery` and brick the device.

### Cross-check

SSH vs USB manifests: geometry agrees exactly (both manifests and both
`preamble.img` GPTs, including swap's GPT-only geometry); `preamble` matches;
`misc`/`uboot` SHAs match; **`boot`/`recovery`/`rootfs` SHAs differ** (USB =
`0xCC`). The USB `backup_gpt.img` is also entirely `0xCC` (it sits at sector
122,159,071, far past the cliff) — so the "backup_gpt signature not found" warning
on the USB run is a **symptom of the cliff, not** the documented "slack after the
last partition" case. The offset formula is validated via SSH only.

## The real lifeline is UMS / fastboot, not rockusb or Maskrom

Decompiling `uboot.img` (gzip FIT → U-Boot binary) shows this is a **Rockchip
Android-style U-Boot** (kernel cmdline carries `androidboot.mode=normal`, and a
`misc`/BCB partition is present). It supports **four** USB/boot modes, of which we
had only tested the worst one:

- **`ums` (USB Mass Storage)** — U-Boot runs `ums mmc 0`, exposing the **entire
  eMMC as a USB block device** to the host. Full `dd` read *and* write of all
  59 GB, standard block device, **no 32 MiB limit, no Maskrom**. This is the
  natural full-device backup *and* restore path for any scope whose bootloader
  still runs. Evidence: `boot mode: ums`, `setenv preboot; ums mmc 0`, `enter UMS!`.
- **`fastboot`** — flashes by partition name (`reboot-fastboot` flag via the
  `misc` BCB), not sector-limited. The write path ZWO-style recovery would use.
- **`recovery`** — Android-style recovery (key combo / BCB).
- **`rockusb`** — the mode we tested; `rockusb … ; rbrom` falls back to BootROM
  only on failure. This is the one with the 32 MiB read cap.

**Implication for the tool:** `seestar-backup --via usb` / `seestar-restore --via
usb` use `rkdeveloptool` rockusb (`rl`/`wl` by sector) — the single mode with the
32 MiB wart. The project should pivot the USB path to **UMS** (full-device `dd`,
both directions, read-back verifiable) or **fastboot** for writes.

**Triggering U-Boot UMS — not yet found.** `reboot ums` over SSH does **not** enter
U-Boot UMS; this kernel does not map "ums" as a reboot mode, so it just reboots
normally. (`reboot loader` → rockusb is mapped; `fastboot`/`recovery` likely are
too — untested.) Finding the correct trigger (kernel reboot-mode map, or writing
the `misc` BCB, or the PMU BOOT_MODE register) is the key open task for the UMS
path.

**Separately discovered — the normal Linux USB mass-storage gadget.** When the
scope is booted normally and USB-C is attached, Linux exposes **only the 54 GB
exFAT data partition** (`seestar`/p8) as a USB disk ("File-Stor Gadget", volume
`Seestar`; macOS auto-mounts it read-write at `/Volumes/Seestar`). This is the
built-in "copy your images off over USB" feature — **data partition only, not a
system-recovery path**, and it is read-write so eject cleanly before unplugging.

## Maskrom — not reachable via the reset button on this unit

Maskrom (`0x350a`) + a usbplug loader is the floor for a *destroyed* bootloader.
Findings:

- **The device carries no usable `db` loader.** `preamble.img` holds the DDR init
  (`DDR Version V1.08 20210825`) + U-Boot SPL (no rockusb); `uboot.img` is
  `u-boot.itb`. The Maskrom USB-download helper (`usbplug`) is nowhere on the eMMC.
- **A correct loader was built** from official Rockchip `rkbin` blobs
  (`rv1126_ddr_924MHz_v1.16.bin` + `rv1126_usbplug_v1.24.bin` + `rv1126_spl_v1.11.bin`,
  merged with official `boot_merger` 1.38 in a linux/amd64 container) →
  `rv1126_loader_v1.16.111.bin`, header `BOOT`, chip tag `6211` (matches `rci`).
  Ready for a Maskrom `db` the moment Maskrom can be entered.
- **The Wi-Fi reset button is not the Maskrom trigger on this unit.** It is not in
  the battery bay (README wrong). Following the apolloscharge procedure exactly —
  **battery removed**, hold reset, connect USB, hold 5 s — still lands in the
  **same `0x110b` Loader** (boot chain runs to U-Boot), never Maskrom (`0x350a`);
  `db` is rejected ("device does not support this operation"). Battery in vs out
  made no difference. Reaching Maskrom here likely needs the **PCB Maskrom test
  point** (not attempted), which is plausibly what ZWO uses with the case open.

**Open question (not testable non-destructively):** the apolloscharge flash uses
`wl 0 seestarOS.img` against (presumably) this same `0x110b` loader. If their write
path succeeds full-size, the 32 MiB cap may be **read-only** (loader maps a 32 MiB
read window) and rockusb `wl` *restore* might work full-size — but reads are
definitely capped, so rockusb *backup* is broken regardless, and we did not write.

**Consequence:** the design's "USB-C download mode is the proven lifeline" claim
is **unproven as written** (it only ever exercised `rl 0 34`). The lifeline most
likely exists via **UMS/fastboot (bootloader intact)** and **Maskrom-via-test-point
(bootloader dead)** — both still to be demonstrated on this hardware.

## Bugs found and fixed during validation (code changed, not committed)

1. **Device-file collection aborted the whole backup on a missing file.** The
   first SSH run imaged all 7.6 GB then failed at `cat /boot/zwoair_license: No
   such file` (an ASIAIR path absent on the S50), writing no manifest. Fixed: a
   missing device file is now probed (`test -e`) and skipped with a warning; a
   file that exists but fails to capture stays fatal. (`backup.py`, +2 tests.)
2. **Wrong license path.** `/boot/zwoair_license` → **`/home/pi/.ZWO/zwoair_license`**
   (confirmed on-device, 302-byte JSON). The `/boot/ASIAIR_Config.txt` entry is
   still bogus (absent on S50) and is now harmlessly skipped.
3. **Swap (p7) was imaged needlessly.** Swap holds volatile paged-out RAM —
   meaningless to back up or restore (restore already refuses active swap) and
   recreated at boot (activated by boot script, not fstab-UUID). Now excluded from
   both SSH and USB paths by partlabel; geometry remains in the GPT. Also fixed a
   latent `--include-data` bug that re-added all partitions (incl. swap).

All 86 unit tests pass. README edited to match (swap not imaged; device-file skip;
cross-check section). **Nothing committed.**

## Required corrections (follow-ups)

**Tool — close the silent-corruption gap (USB path hashes host-side only):**
- Reject any imaged region that is entirely `0xCC` (fill pattern) in USB backup.
- Make a missing `backup_gpt` `EFI PART` signature **fatal** in USB mode (SSH
  proves it exists; its absence over USB means a failed/truncated read).
- Restore-side: refuse to `wl` an all-`0xCC` image.
- These would have caught this failure immediately.

**Docs — several claims are now false:**
- `reboot loader` USB backup/restore is **not** full-device capable (32 MiB cap);
  it is not a recovery lifeline on this hardware.
- "No DRAM-init loader blob is needed" is false beyond 32 MiB — Maskrom + a
  usbplug loader is required for full access.
- The Maskrom button is the **exterior Wi-Fi reset button, not in the battery
  bay**, and even it did not trigger Maskrom here — Maskrom likely needs a PCB
  test point. The "proven lifeline" framing must be downgraded to "unverified;
  needs test-point access" until demonstrated.

**Next validation steps (in priority order):**
1. **Test UMS** — trigger U-Boot `ums mmc 0` (reboot-mode or `misc` BCB), confirm
   the host sees the full ~59 GB eMMC as a block device, `dd` a full read, and
   (carefully) a round-trip. This is the most promising full-device path and needs
   no Maskrom. If it works, repoint `--via usb` at UMS.
2. **Test fastboot** — `reboot fastboot`, confirm partition flashing for restore.
3. **Maskrom** — locate the RV1126 Maskrom test point, enter Maskrom,
   `db rv1126_loader_v1.16.111.bin`, confirm `rl 65536 1` returns real data. The
   loader is already built and chip-matched.

## Evidence artifacts

- `~/seestar-bk-ssh-20261114` — validated SSH golden bundle (+ NAS copy).
- `~/seestar-bk-usb-20261114` — **INVALID** USB bundle (`0xCC` past 32 MiB);
  passes `--verify-only` but is not restorable. Keep only as labeled evidence.
- Built loader + probe captures under the session scratchpad `rkbin-build/`.
