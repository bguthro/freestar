# Backup & recovery path validation — Seestar S50

On-hardware validation of `freestar-backup`/`freestar-restore` acquisition and
recovery paths against a real Seestar S50 (`ZWO SeeStar Board V0.1
(Rockchip-RV1126-Linux)`, armv7l, SAMSUNG eMMC 122,159,104 sectors / 59,648 MB,
SoC chip tag `6211` = RV1126). Newest results first; the original 2026-11-14
record is kept at the end for history.

## Current status (updated 2026-12-02)

| Path | Result |
|---|---|
| **SSH (`dd` over SSH)** | **PASS**: complete, integrity-verified golden backup (2026-11-14) |
| **USB, plain rockusb (`reboot loader` / reset button, `ld` says `Loader`)** | **FAIL, by design unusable**: can't address past 32 MiB; silently returns `0xCC`. The tool now refuses to read or write in this mode |
| **USB Maskrom (`rd 3` + `db` loader), `freestar-backup`/`freestar-restore --via usb`** | **PASS**: reachable on a healthy unit with no case opening; full-eMMC dump, write round-trip, tool backup, and a **real brick recovery** (deliberately broken `rootfs` restored and booted) all verified on hardware |

**Bottom line:** a scope whose Linux won't boot, as long as U-Boot (p1) is
intact, is recoverable over USB-C: battery out, hold reset, plug in, then
`freestar-restore --via usb --offline --loader <loader> …`. Still open, M4 only:
reaching Maskrom if U-Boot itself is broken.

Details and evidence: [2026-12-02](#2026-12-02--software-only-maskrom-validated) below. The
[2026-11-14 record](#2026-11-14--original-record) at the end is kept for
history; where it conflicts with 2026-12-02 (Maskrom "not reachable", "no loader
needed", PID `0x350a`, recovery "OPEN"), 2026-12-02 is correct.

## 2026-12-02 — software-only Maskrom, validated

Prompted by a contributed procedure
([`docs/software_only_maskrom_mode_seestar_S50.txt`](../software_only_maskrom_mode_seestar_S50.txt)):
enter U-Boot rockusb, then `rkdeveloptool rd 3`. Reproduced on the same unit.

### Procedure that worked

1. **Battery out.** Hold the bottom reset button, plug USB-C into the host (USB
   powers the board), keep holding ~5 s, release. (With the battery *in*,
   plugging in USB alone did not enumerate anything — the board stayed off.)
2. `rkdeveloptool ld` → `Vid=0x2207,Pid=0x110b … Loader` (U-Boot rockusb, the
   32 MiB-capped mode).
3. `rkdeveloptool rd 3` → `Reset Device OK.` — subcode 3 is
   `RST_RESETMASKROM_SUBCODE` (`RKComm.h`): U-Boot sets the boot-mode register
   and resets into the BootROM. This is the "PMU BOOT_MODE" route listed as untried
   in the 2026-11-14 record, done for us by U-Boot.
4. `rkdeveloptool ld` → `Vid=0x2207,Pid=0x110b … Maskrom`.
5. `rkdeveloptool db rv1126_loader_v1.16.111.bin` (RAM only — writes nothing to
   flash) → `Downloading bootloader succeeded.` Device still reports `Maskrom`.
6. `rl`/`rfi` now work across the whole eMMC.

### Evidence

**Mode is identified by `bcdUSB`, not PID.** `RKScan.cpp` classifies a device
as Maskrom when `bcdUSB & 1 == 0`, else Loader. On RV1126 both modes are PID
`0x110b`:

| | rockusb (before `rd 3`) | Maskrom (after) |
|---|---|---|
| `idProduct` | `0x110b` | `0x110b` |
| `bcdUSB` | `0x0201` → Loader | `0x0200` → Maskrom |
| `bcdDevice` | `0x0223` | `0x0100` (different firmware answering) |

**Bare Maskrom (no `db`) cannot touch flash.** `rl 0 1`, `rl 65536 1`,
`rl 1277952 1` → `Read LBA failed!` (rc=1, empty file); `rfi` → `Read Flash
Info failed!`. It fails cleanly — no `0xCC`, no false success. The BootROM only
accepts the 471/472 loader upload; `rl`/`wl` are served by the usbplug that `db`
loads.

**After `db`, no cliff.** `rfi` → SAMSUNG, 122,159,104 sectors. Reads compared
against the 2026-11-14 SSH golden bundle:

| read | golden image | result |
|---|---|---|
| `rl 0 1` | `preamble.img` | match |
| `rl 65535 1`, `65536 1`, `70000 1` | `boot.img` (zeros there) | match, not `0xCC` |
| `rl 1277952 1` | `rootfs.img` | match (zero sector) |
| `rl 122159071 1` | `backup_gpt.img` | match (real data) |
| `rl 163840 2048` (1 MiB) | `recovery.img`+0 | **SHA-256 match**, 2047/2048 non-zero sectors |
| `rl 1277952 2048` (1 MiB) | `rootfs.img`+0 | **SHA-256 match** |
| `rl 1482752 2048` (1 MiB) | `rootfs.img`+100 MiB | **SHA-256 match**, 2023/2048 non-zero sectors |

**Full-device dump — PASS.** `rl 0 122159104 full_emmc.img` in Maskrom (after
`db`): rc=0, 58 min (~18 MB/s, USB 2.0), 62,545,461,248 bytes = exactly
122,159,104 sectors. Scan of all 59,648 MiB: **zero** all-`0xCC` chunks. Region
compare against the SSH golden bundle:

| region | result |
|---|---|
| `preamble`, `uboot`, `misc`, `boot`, `recovery` | **SHA-256 match** |
| `rootfs` (5 GiB) | **SHA-256 match** |
| `backup_gpt` (sector 122,159,071) | **SHA-256 match** |
| `pi` (512 MiB, rw `/home/pi`) | differs — 476/131,072 4K blocks (1.9 MB) in 31 runs, all in ext4 superblock/group-metadata areas; superblock `mnt_count` 20→4 and `lastcheck` changed (fsck + remounts since 11-14; scope clock unset). Legitimate filesystem activity, not a read error — and the golden `pi` was itself a live `dd` of a mounted rw fs. |

This is the first verified **full-device** USB backup of the unit, including the
swap and exFAT data partitions that the SSH bundle excludes. Sha256 of the raw
image: `17b7e5f939c9412059a705b91cc7d7692bd9f51ea9fb05b1f8d8e4ad5f6de9c8`.
Bundle (raw image, loader, comparison report, README) archived to the NAS as
`seestar-bk-maskrom-20261202.tar.zst` (19.3 GB, sha256
`1085f81214214d8ed5b261190cf0b1d2651a8495fef6f263181f6ec34ff6b8c1`, + `.sha256`)
under `/volume1/bguthro/Seestar/backup-2026-12-02/`; verified with `sha256sum`
on the NAS. Local copies deleted. It is ~8x the 11-14 archive because it includes
the exFAT data partition (~28 GB of saved images, compresses only to ~0.6).

> **Copy to the NAS over SSH, not SMB.** The first `cp` over the SMB mount
> silently corrupted 43.7 MB of the 19.3 GB file (same size, no error); `rsync
> --inplace` over SSH repaired it. Always verify with a NAS-side hash.

### Corrections to the 2026-11-14 record (below)

- **Maskrom is reachable on a healthy unit, software-only, no case opening:**
  reset-button rockusb → `rd 3`. The PCB test point is not needed. (It can also
  presumably follow `reboot loader` on a booting unit — not re-tested.)
- **RV1126 Maskrom is `0x110b`, not `0x350a`** (`0x350a` is another Rockchip
  SoC). Trust only the `Loader`/`Maskrom` word in `ld` output. The test fixture
  `tools/tests/test_rkdeveloptool.py` also uses `0x350a`.
- **Bare Maskrom needs a `db` loader.** The `canOPENER.sh` "`rl 0`/`wl 0` with no
  `db`" claim is false on this unit; `rv1126_loader_v1.16.111.bin` is
  **required**, not "unnecessary".
- **The 32 MiB cliff is specific to ZWO's U-Boot rockusb.** Rockchip's usbplug
  (via `db`) reads the full device.

### Recovery-model impact

The "awkward middle" (rootfs bad, bootloader intact, no SSH) now has a
no-disassembly path: **reset button → rockusb → `rd 3` → `db` → `wl`.** It
reaches every failure mode in the 2026-11-14 recovery-model table that leaves
U-Boot working (the
`rd 3` step needs U-Boot's rockusb).
**Reads, writes and a real brick recovery are all proven** (write test and
rehearsal below). Prerequisite (A) is met: a scope with a broken `rootfs` and an
intact U-Boot is recoverable over USB-C with no case opening.

### Write round-trip on `misc` — PASS

In Maskrom after `db`. `misc` (p2, sector 24,576, 4 MiB) was first read and
matched the golden `misc.img` (`0558d40d…`); only offsets 0 and 16 KiB (BCB)
are non-zero. Writing the same bytes back would prove nothing (a no-op write
also "passes"), so the test wrote *changed* data into the unused zero tail,
never touching the BCB blocks:

| step | result |
|---|---|
| `wl 30720 pattern.bin` — 1 MiB `/dev/urandom` at misc +3 MiB | rc=0 |
| `rl 30720 2048` | **SHA-256 identical** to the pattern |
| `wl 30720` original 1 MiB of zeros | rc=0 |
| `rl 24576 8192` (whole `misc`) | **`0558d40d…`** = pre-test read = golden |
| `rkdeveloptool rd`, then battery in + power button | normal boot; Linux `dd` of `/dev/mmcblk0p2` (4 MiB) → **`0558d40d…`** |

Note: `rd` (plain reset) from Maskrom with the battery out left the scope
**powered off** (one battery LED, nothing on USB) rather than rebooting it.
Reinstall the battery and press power to boot normally.

### Brick-recovery rehearsal (`rootfs`) — PASS

Restored from the 2026-11-14 SSH bundle with the repo tool (`--via usb`, which
drives `rd 3` + `db` itself):

| step | result |
|---|---|
| pre-check (Maskrom + `db`) | `rl 1277952 2048` = bundle `rootfs.img` first MiB; ext4 magic `0xef53` |
| **break**: `wl 1277952` 1 MiB of zeros | read back all-zero; ext4 magic gone |
| `rd`, battery in, power | **no boot**: power LED yellow, no USB device, no `Seestar` disk, `seestar.local` unresolvable for 2.5+ min |
| battery out, hold reset, plug in USB-C | `ld` → `Loader` (U-Boot intact, so rockusb still reachable) |
| `freestar-restore --bundle seestar-bk-ssh-20261114 --targets rootfs --via usb --offline --dry-run --loader …` | `rd 3` + `db` done by the tool; plan `rootfs` → p6, 5 GiB |
| same, with `--i-understand-foreign-device --yes` | `restore complete`, rc=0, **6:14** (~14 MB/s) |
| `rl 1277952 10485760` (full read-back, 4:53) | sha256 `32219027…c55369` = golden image = manifest |
| `rd`, battery in, power | three beeps, **booted**: `Seestar` disk mounted, SSH up, `/` = p6 ro, `/home/pi` = p5 rw |
| on-device `sha256sum /dev/mmcblk0p6` | `3221902717c80461e8b5ad33225b23edb50575285e39b19a0f98a7dfc6c55369`, identical |

### Building the loader (macOS, no `boot_merger`)

From `rockchip-linux/rkbin` (sparse checkout of `RKBOOT/` + `bin/rv11/`):
`RV1126MINIALL.ini` → ddr `rv1126_ddr_924MHz_v1.16.bin`, usbplug
`rv1126_usbplug_v1.24.bin`, spl `rv1126_spl_v1.11.bin`. Copy it to `config.ini`
and run `rkdeveloptool pack`. **`pack` has an off-by-one:** it stores
`LOADER1`/`LOADER2` at slots 1–2 of a 2-entry array and then fails with
`parseLoader failed!`; renumber them to `LOADER0`/`LOADER1` in the copy. Output:
`rv1126_loader_v1.16.111.bin`, 313,678 bytes, sha256
`69fd1c0954705d65c9586596ea8d42624c5efb810757c924557773b036577fe2`. Kept
inside the NAS archive above.

### Follow-ups

- Done: `tools/README.md` (new "Entering Maskrom" procedure; `--via usb` only
  from Maskrom + `db`), design doc §3.5/§7/R2, and the test fixture PID
  (`0x350a` → `0x110b`).
- Done: `--via usb` now drives `rd 3` + `db` itself (`prepare_maskrom`, new
  `--loader` option), refuses anything but Loader→Maskrom, and cross-checks the
  `rfi` flash size against the GPT. Validated on hardware 2026-12-02:
  `freestar-restore --via usb --offline --dry-run` from `Loader` (rd 3 + db + GPT
  read) and again from an already-prepared Maskrom (only `ld`, `rfi`, `rl 0`
  issued); `freestar-backup --via usb` (5:45, `--verify-only` OK) SHA-256-matched
  the 11-14 SSH bundle for preamble, uboot, misc, boot, recovery, rootfs and
  backup_gpt, with only the read-write `pi` differing.
- Done: brick-recovery rehearsal (`rootfs` deliberately broken, restored over
  Maskrom with the tool, booted; see above).
- Open (M4 only): how Maskrom is reached if U-Boot itself is broken (BootROM
  auto-entry or the PCB test point, both untested).

---

## 2026-11-14 — original record

> Historical. Superseded where it conflicts with [2026-12-02](#2026-12-02--software-only-maskrom-validated) above.

### Outcome

| Path | Result |
|---|---|
| **SSH (`dd` over SSH)** | **PASS** — complete, integrity-verified, trustworthy golden backup |
| **USB loader-mode (`--via usb`, `reboot loader`)** | **FAIL** — silently captures `0xCC` fill past 32 MiB and reports success |
| **USB Maskrom (full-device lifeline)** | **NOT REACHABLE on a healthy unit without a PCB test point** — but the 32 MiB cliff is a rockusb artifact, *not* a Maskrom limit; Maskrom itself has no cliff |

Headline: **the SSH path is validated; the `reboot loader` USB path is proven
unsafe (silent truncation at 32 MiB). The full-device Maskrom lifeline is real and
cliff-free — community-tested `rl 0 <whole-disk>` / `wl 0` in bare Maskrom with no
loader — but could not be entered on this *healthy* unit, because the BootROM only
falls into Maskrom when the bootloader is absent (i.e. on a genuine brick, where it
auto-enters). Three real tool bugs were found and fixed along the way.

### SSH path — PASS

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

### USB loader-mode path — FAIL (silent 32 MiB truncation)

Entering USB mode via `ssh … reboot loader` lands in the **U-Boot rockusb
loader** (`Vid=0x2207 Pid=0x110b`, "Loader"). On this device that loader can only
read the **first 32 MiB (sector 65536)** of the eMMC. Every read at or past that
sector returns `0xCC` fill — with `rc=0` and a "Read LBA to file (100%)" success
message.

#### Evidence (all `rc=0`)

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

#### Cross-check

SSH vs USB manifests: geometry agrees exactly (both manifests and both
`preamble.img` GPTs, including swap's GPT-only geometry); `preamble` matches;
`misc`/`uboot` SHAs match; **`boot`/`recovery`/`rootfs` SHAs differ** (USB =
`0xCC`). The USB `backup_gpt.img` is also entirely `0xCC` (it sits at sector
122,159,071, far past the cliff) — so the "backup_gpt signature not found" warning
on the USB run is a **symptom of the cliff, not** the documented "slack after the
last partition" case. The offset formula is validated via SSH only.

### The real lifeline is UMS / fastboot, not rockusb or Maskrom

> **Superseded (2026-12-02):** Maskrom via `rd 3` + `db` turned out to be the
> working full-device path; UMS/fastboot were not needed. See [Revisited 2026-12-02](#2026-12-02--software-only-maskrom-validated).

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

**Implication for the tool:** `freestar-backup --via usb` / `freestar-restore --via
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

### Maskrom — the real lifeline, but not enterable on a healthy unit

> **Superseded (2026-12-02):** Maskrom *is* enterable on a healthy unit
> (reset-button rockusb → `rd 3`); its PID is `0x110b`; bare Maskrom needs a `db`
> loader. See [Revisited 2026-12-02](#2026-12-02--software-only-maskrom-validated).

**Maskrom (`0x350a`) has no 32 MiB cliff and needs no loader.** The 32 MiB cap is
specific to U-Boot's rockusb (`0x110b`) — the mode we kept entering. The community
recovery script (`cgobat/seestar-s50_img`'s `canOPENER.sh`, a fork of
apolloscharge) backs up with **`rkdeveloptool rl 0 122159104 dump_seestar.img`**
(the *entire* eMMC) and restores with **`wl 0 Freestar.img`**, in **bare Maskrom
with no `db` step at all**. So on this SoC the BootROM services full-device
`rl`/`wl` directly — which also means **the `rv1126_loader` we built via
`boot_merger` was unnecessary for this path** (kept for reference regardless).

> Caveat on `canOPENER.sh`: it is beta and **buggy as committed** — a dangling
> `elif` with no opening `if`, and `$action` is never read, so it won't run as-is.
> Its `rkdeveloptool` commands are the reference; its control flow is broken.
> Its only "in Maskrom?" check is `ld` exiting 0, which is also true of `0x110b`
> Loader — so **trust the `Maskrom`/`0x350a` string in `ld` output, not the LEDs
> and not the exit code.**

**Why we could never enter Maskrom on this (healthy) unit.** The Rockchip BootROM
enters Maskrom only when it can't load a valid bootloader. This scope's bootloader
is intact, so every entry attempt ran the boot chain through to U-Boot's rockusb
(`0x110b`) instead:

- `reboot loader` → `0x110b` (rockusb, 32 MiB cliff).
- `reboot maskrom` and `reboot ums` → **just reboot normally** (this kernel maps
  only `loader`, not `maskrom`/`ums`).
- Wi-Fi reset button, **battery in and battery out**, following the cgobat/
  apolloscharge sequence exactly → `0x110b` every time. The Wi-Fi reset button is
  **not** the hardware Maskrom pin (and it is not in the battery bay — README was
  wrong). "No LEDs" is not a reliable Maskrom indicator; `ld` always said `Loader`.

**So the lifeline is real where it matters.** On a *genuinely bricked* scope (dead
bootloader) the BootROM **auto-falls into Maskrom**, where cgobat's full-device
`rl 0`/`wl 0` work with no cliff and no loader — that is the actual recovery path.
On a *healthy* unit Maskrom is reachable only by forcing it: the **PCB Maskrom test
point** (short a flash line during power-on so the BootROM fails to read flash;
requires opening the case — not attempted, plausibly what ZWO uses), or writing the
**PMU BOOT_MODE register** via `/dev/mem` (not attempted — register-poking).

**Consequence:** the design's "USB-C download mode is the proven lifeline" claim is
correct *in spirit* (a real brick auto-enters Maskrom and recovers), but it was
never actually exercised here, and the specific `--via usb` rockusb path the tool
uses is the wrong, 32 MiB-limited mode. For a scope that still boots, **UMS/fastboot**
(see above) is the full-device path; for a dead bootloader, **Maskrom** is.

### Recovery model — can we un-brick a bad rootfs write? (OPEN — blocks Freestar)

> **Resolved (2026-12-02): yes.** A deliberately broken `rootfs` was restored
> over USB Maskrom with `freestar-restore --via usb --offline` and the scope booted.
> See [Brick-recovery rehearsal](#brick-recovery-rehearsal-rootfs--pass).

This is the question that matters for the project's "never brick it" principle:
**if we write an experimental rootfs and it won't boot (no SSH), can we recover?**
The answer today is *not reliably* — there is a gap that must be closed before any
experimental rootfs write.

**Failure modes and what each leaves reachable:**

| What breaks | SSH? | USB mode reachable without Linux | Can rewrite rootfs (sector ~1,277,952 / 624 MiB)? |
|---|---|---|---|
| rootfs content bad, bootloader intact | ❌ | **U-Boot rockusb `0x110b`** (hold Wi-Fi reset at power-on — confirmed this session) | ❌ **rockusb is 32 MiB-capped**; rootfs is far past it. Writes untested/unverifiable. |
| bootloader (idbloader/U-Boot) dead | ❌ | **Maskrom `0x350a`** (BootROM auto-enters) | ✅ `wl 0` full-disk, no cliff, no loader |
| device still boots Linux | ✅ | — | ✅ SSH restore, or UMS/fastboot |

**The awkward middle is a rootfs-only break:** too healthy to auto-enter Maskrom
(bootloader is fine), too broken for SSH. You *can* reach U-Boot rockusb with no
Linux (hold reset at power-on → `0x110b`), but that mode's 32 MiB cap means `wl`
likely can't reach rootfs at 624 MiB — and we could **not verify writes
non-destructively** (reads past 32 MiB return `0xCC`, so a past-32 MiB write can't
be read back to confirm). A *worse* break (dead bootloader) is paradoxically
*more* recoverable (auto-Maskrom).

**Paths that would recover a rootfs-only break, by confidence:**
1. **Maskrom via PCB test point** — full `wl 0`, works for every failure mode.
   Needs opening the case once. *Not yet located/verified.* The bulletproof option.
2. **fastboot** (`fastboot flash rootfs …`, by partition, not sector-capped) —
   trigger unverified. Candidate: write a fastboot BCB to `misc` (p3 @ 12 MiB,
   *within* the 32 MiB rockusb window) via reset-button rockusb, reboot → U-Boot
   reads BCB → fastboot. Plausible, no disassembly, untested.
3. **UMS** full-eMMC block device — trigger unverified (`reboot ums` not mapped).
4. **rockusb `wl`** from reset-button mode — only if writes aren't 32 MiB-capped.
   Untested, unverifiable non-destructively.

**Prerequisite before any experimental rootfs write — validation plan:**
- **(A) Prove the Maskrom test point.** Locate the RV1126 Maskrom pad on the S50
  board; short it during power-on; confirm `rkdeveloptool ld` → `Maskrom`/`0x350a`;
  read-only `rl 65536 1` must return real data (no `0xCC`). One-time, gives a
  universal recovery guarantee for the whole project.
- **(B) Prove fastboot** as the no-disassembly path: craft a bootloader_message
  (BCB) with `boot-fastboot`, `wl` it to `misc` from reset-button rockusb, power-
  cycle, confirm the host sees a fastboot device, `fastboot getvar all` (read-only)
  — then, on a throwaway target only, `fastboot flash` a known-good partition and
  boot-test. Do NOT exercise destructive writes until (A) is a proven safety net.

Until (A) or (B) is demonstrated, treat **SSH backup as the safety net and do not
rely on being able to recover a non-booting rootfs over USB.**

### Bugs found and fixed during validation (code changed, not committed)

> (Since committed: `19683e2`.)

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

### Required corrections (follow-ups)

> **Status (2026-12-02):** the docs corrections and the Maskrom path are done
> (see [Follow-ups](#follow-ups)). The "reject all-`0xCC`" guards were not added;
> instead the tool refuses rockusb mode entirely and checks the `rfi` size against the GPT.

**Tool — close the silent-corruption gap (USB path hashes host-side only):**
- Reject any imaged region that is entirely `0xCC` (fill pattern) in USB backup.
- Make a missing `backup_gpt` `EFI PART` signature **fatal** in USB mode (SSH
  proves it exists; its absence over USB means a failed/truncated read).
- Restore-side: refuse to `wl` an all-`0xCC` image.
- These would have caught this failure immediately.

**Docs — claims to correct:**
- `reboot loader` USB backup/restore (the `--via usb` rockusb path) is **not**
  full-device capable (32 MiB cap); it is not the recovery lifeline.
- "No DRAM-init loader blob is needed" is actually **true for bare Maskrom**
  (cgobat's `rl 0`/`wl 0` use none) — but it was written about the 32 MiB-capped
  rockusb path, conflating two different modes. State the mode explicitly.
- The Maskrom button is the **exterior Wi-Fi reset button, not in the battery bay**,
  and it did **not** trigger Maskrom here — because a healthy bootloader never
  falls into Maskrom. Downgrade "proven lifeline" to: *auto-entered on a real
  brick; on a healthy unit needs a PCB test point; demonstrated only via the
  community script, not on this unit.*

**Next validation steps (in priority order):**
1. **Test UMS** — trigger U-Boot `ums mmc 0` (reboot-mode or `misc` BCB), confirm
   the host sees the full ~59 GB eMMC as a block device, `dd` a full read, and
   (carefully) a round-trip. This is the most promising full-device path and needs
   no Maskrom. If it works, repoint `--via usb` at UMS. (`reboot ums` is **not**
   mapped by this kernel — needs another trigger.)
2. **Test fastboot** — `reboot fastboot`, confirm partition flashing for restore.
3. **Maskrom** — only reachable on a healthy unit by forcing it: the **PCB Maskrom
   test point**, or writing the PMU BOOT_MODE register via `/dev/mem`. Once in
   `0x350a`, **no `db`/loader is needed** — `rl 0 122159104` / `wl 0` work directly
   (per `canOPENER.sh`); confirm with a read-only `rl 65536 1` (expect real data,
   no `0xCC`).

### Evidence artifacts

- `~/seestar-bk-ssh-20261114` — validated SSH golden bundle; also on the NAS as a
  checksum-verified `seestar-bk-ssh-20261114.tar.zst` (+ `.sha256`).
- The INVALID USB bundle (`0xCC` past 32 MiB; passed `--verify-only` yet
  unrestorable) was **deleted** after it served as evidence.
- `rv1126_loader_v1.16.111.bin` (built, chip-matched) + rockusb probe captures
  under the session scratchpad `rkbin-build/` — unnecessary for Maskrom, kept for
  reference.
