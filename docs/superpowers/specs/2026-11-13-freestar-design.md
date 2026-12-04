# Freestar — Design Document

- **Status:** Approved (2026-11-13) — ready for the planning stage
- **Date:** 2026-11-13
- **Name:** written as "SeestarOS"; the project was renamed **Freestar** on 2026-12-04 so it doesn't read as ZWO's. The text now uses the new name.
- **Target hardware:** the ZWO Seestar family — **S50** and **S30** (Rockchip RV1126, ARMv7l **32-bit**) and **S30 Pro** and **S50 Pro** (**64-bit aarch64**, Rockchip "1126bp"-class SoC, exact silicon unresolved). S30 Plus / S80 are the same two families and likely supportable but not prioritized. **The S50 is the only unit on hand and is the validation vehicle; the other models are designed-for and validated as hardware/testers become available (A6).**
- **Scope of this document:** the *what* and *why* of an open-source operating system for Seestar devices, the constraints that bound it, and a brick-safe path to get there. It is not an implementation plan; a follow-up plan turns this into steps.

---

## 0. Decisions resolved (2026-11-13)

Owner decisions and documented author's-calls from the brainstorming + builder review. These bind the sections below.

**Owner decisions:**
- **D1 — M1 may use an interim bridge.** The first shippable milestone may call the stock proprietary astro libraries still on disk to reach parity sooner; the first *fully-open* public release comes later (M3). M1 is a fast, reversible, personally-usable milestone, not yet blob-free.
- **D2 — Hybrid end-state is acceptable.** If secure boot proves enforced (§3.3), "stock-signed kernel + open out-of-tree modules + open rootfs + open userspace" is an acceptable destination; owning the bootloader (M4) becomes optional/best-effort. The project stays viable on any S50.
- **D3 — Parity pins to a snapshot, left open to move.** Target a specific stock firmware + app version range as a bounded, one-time parity effort. Updating to newer ZWO versions later is *assumed likely but not committed to, and explicitly not precluded.* No ongoing protocol-tracking obligation is taken on.
- **D4 — Clean-room = spec/GPL-source boundary.** Shipped daemon code is implemented only from `seestar-spec` and from GPL driver source — never copied from the proprietary decompilation. The same contributors may do both as long as they implement from the spec, with provenance documented. (Pragmatic for a solo/small-team start; see R6.)
- **D5 — Repo posture.** Designed with community-OSS discipline (clean-room, reproducible builds, contributor-ready), but **developed in a private repo first and opened publicly once it works.**
- **D6 — Blob bar.** Software-freedom, not blob-purity: every driver is rebuildable source; closed firmware that merely loads into a peripheral (Wi-Fi) is fine, as is the one unavoidable Rockchip DRAM-init/TPL (+ maybe TEE) blob on the main CPU (§3.4).
- **D7 — Scope.** Parity first, features later; LAN only (no ZWO cloud/remote); stock mount-head firmware kept and driven, not reflashed.
- **D8 — Multi-model is a design goal, not just S50.** Freestar must be architected to run on S50, S30 (32-bit) and S30 Pro, S50 Pro (64-bit aarch64) — the latter two running 64-bit OSes. The architecture must be model- and arch-portable from the start, even though validation begins on the S50 alone.

**Author's calls (settle unless the owner objects):**
- **A1 — `seestar-spec` is a behavioral contract, not just a name catalog** (verified: prose chapters with sequencing/state and error semantics, per-channel reply framing, and catalog entries carrying full JSON Schemas + side-effect tiers; the mount-head serial command set is covered too). ⇒ M1 implements against an existing contract; no spec-writing phase is needed first.
- **A2 — Device-internal hardware interfaces** (focuser `eaf`, filter wheel, heater, LED/beeper, battery). *Revised 2026-12-02:* ZWO's drivers for these have **no public source** (`docs/validation/kernel-source.md`), although they declare GPL. Their interfaces therefore come from **clean-room behavioural specs** in `docs/specs/drivers/`, written from analysis of the shipped modules. Open drivers are implemented from those specs, public datasheets and public GPL source only, so D4 applies exactly as it does to the daemons. (A GPL source request to ZWO remains open; the owner decides.)
- **A3 — The Freestar updater refuses genuine ZWO OTAs by default.** When the stock app offers a real ZWO firmware update, the Freestar updater (ports 4350/4361) **does not install it** (which would revert/brick a non-stock device); it reports "up to date" / declines. Returning to stock is instead an explicit, owner-initiated `freestar-restore` operation (§7). This resolves the tension between updater parity (G1) and the anti-"one update away" intent (§1).
- **A4 — Parity acceptance is measured, not eyeballed.** Protocol parity = the emulator-oracle diff and an on-device conformance suite pass against the pinned baseline (D3). Imaging parity (AG4) = the raw sensor frames match stock characteristics and a stacked reference-target result is within a documented tolerance (e.g. SNR/FWHM) of stock. When G3 (no proprietary on-CPU app code) and AG4 (no quality regression) collide, the resolution is **match the result via open reimplementation**; if a capability provably cannot be matched openly, it is surfaced as a documented per-model limitation rather than silently degraded.
- **A5 — A second S50 is recommended** for the M2 secure-boot experiment and backup/restore validation (even USB-C recovery carries first-time risk). See R7.
- **A6 — Design-for-all-models, validate-per-model-as-hardware-allows.** Because only an S50 is on hand, the plan architects for every target model now (runtime model/arch detection, a hardware-abstraction boundary, dual-arch builds, per-model partition/OTA/recovery profiles), develops the non-S50 models against their firmware + `seestar-spec` + the emulator, and gates *on-device* parity claims per model on access to that unit (owned, borrowed, or a community tester). A model is "supported" only once validated on real hardware; until then it is "implemented, unvalidated."

## 1. Intent and why

The owner of a Seestar should be able to run software **they** control on the device, and should never be one vendor firmware update away from a telescope that no longer does what it used to. This is a **right-to-repair / software-freedom** project, not a feature project.

The driving goal is **ownership and durability of capability**, expressed as two commitments:

1. **Parity first.** Freestar does *everything the stock device does today*, measured against an independent protocol specification, before it adds anything new.
2. **Openness all the way down, eventually.** The destination is a fully open Linux stack — bootloader, kernel, and drivers all buildable from source — with only the kind of closed firmware blobs any mainstream Linux distribution tolerates (plus the one unavoidable Rockchip boot blob, §3.4). Where secure boot is fused on, the accepted destination is the hybrid end-state (D2) rather than owning the signed boot chain.

New features are explicitly **later**. The value proposition on day one is independence, not novelty.

---

## 2. Goals, non-goals, anti-goals

### Goals
- **G1 — Behavioral parity** with stock firmware, measured against the clean-room [`seestar-spec`](https://github.com/) protocol specification: the control protocol (TCP 4700), guider (4400), image/file sockets (4800/4801/4804), video (4554/4555), discovery (UDP 4720), HTTP (80), and the updater (4350/4361).
- **G2 — Dual client compatibility on the LAN.** Both the **stock ZWO phone app** (on the local network) and **open clients** (`seestar_alp`, INDI, custom) work against Freestar, because Freestar speaks the same wire protocols on the same ports.
- **G3 — Software freedom.** Every driver is source the owner can read, patch, and rebuild. The end-state ships no proprietary on-CPU *application/driver* code (notably not `librkaiq` or `rknn`).
- **G4 — Never-brick guarantee, with a proven floor.** Any transition is reversible, and there is always a recovery path back to a known-good state that does not require destroying the device to use.
- **G5 — Full disk backup and restore.** The owner can image the device to their own machine and restore it — a personal "factory image" they hold, independent of ZWO.
- **G6 — Community-OSS posture, private-first delivery (D5).** Built with community-OSS discipline from day one — clear licensing, documented clean-room provenance (D4), reproducible builds, milestones outside contributors can pick up — but developed in a **private** repo and opened publicly once it works.
- **G7 — Multi-model, multi-arch portability (D8).** One Freestar codebase targets the whole family: S50 and S30 (RV1126, 32-bit armhf) and S30 Pro and S50 Pro (64-bit aarch64). It detects model and architecture at runtime (as the stock single-binary does, via `/proc/device-tree/model`) and selects per-model hardware, pipeline, partition and recovery profiles behind a hardware-abstraction boundary. Builds for both architectures.

### Non-goals
- **NG1 — Cloud/remote access through ZWO's infrastructure.** The Kalay/IOTC remote path (used by the app when away from home) is **out of scope.** Remote access, if wanted, is left to the owner's own VPN/tunnel over the LAN protocols. Rationale: reproducing it means impersonating a licensed device to ZWO's servers (per-device UID, SDK licence) — legally and technically fraught, and not part of "repair."
- **NG2 — New features** (beyond parity) in the initial releases.
- **NG3 — Mount-head (telescope motor controller) firmware replacement.** The mount is a separate microcontroller driven over a serial link; stock works and is driven, not reflashed. Out of scope.
- **NG4 — S30 Plus / S80 not prioritized.** They belong to the same two families (32-bit / 64-bit) as the supported models and are likely supportable with little extra work, but are not targets of the initial effort. (This replaces an earlier, now-retired non-goal that deferred *all* non-S50 models — superseded by D8/G7.)

### Anti-goals (these make the project a failure even if it "works")
- **AG1 — Any shipped Freestar component derived from the decompiled/Ghidra firmware.** The product must be **clean-room from `seestar-spec`**, or it cannot be distributed as open source. Decompiled code is for understanding only, never for copying.
- **AG2 — A transition that can brick a device with no recovery.** If recovery isn't proven for a step, that step doesn't ship.
- **AG3 — Dependence on ZWO's cloud, account system, or private signing keys.** Freestar must never redistribute a ZWO secret, and must never require ZWO servers to function.
- **AG4 — Degrading the core astrophotography result** relative to stock in the name of openness.

---

## 3. The device, as validated on real hardware (S50)

All facts in this section were confirmed by read-only inspection of a running S50 (`bguthro@seestar.local`) and its extracted firmware, except where marked *inferred*.

### 3.1 SoC, OS, storage
- **SoC:** Rockchip RV1126, ARMv7l (32-bit). Model string: `ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)`.
- **OS:** Debian 10, kernel **4.19.111** (Rockchip BSP vintage).
- **Storage:** ~58 GB eMMC, **GPT** partition table. Root is **read-only**; remounted read-write only during updates.

### 3.2 Partition map (eMMC `mmcblk0`)

| Part | Label | Size | Role | Mount |
|---|---|---|---|---|
| p1 | `uboot` | 4 MB | Bootloader | — |
| p2 | `misc` | 4 MB | Rockchip boot-mode/recovery command block (BCB) | — |
| p3 | `boot` | 64 MB | Kernel + DTB + ramdisk (**signed FIT**) | — |
| p4 | `recovery` | 32 MB | Recovery image (**signed FIT**) | — |
| p5 | `pi` | 512 MB | User config (ext4) | `/home/pi` |
| p6 | `rootfs` | 5 GB | Main OS (ext4, **ro**) | `/` |
| p7 | `swap` | 2 GB | Swap | (swap) |
| p8 | `Seestar` | 51 GB | Captured images / data (exFAT) | `/boot/Image` |

- Root is selected by `root=PARTUUID=614e0000-0000-…`; bootloader is Rockchip Android-style (`androidboot.mode=normal`, `storagemedia=emmc`), so a **`misc` + `recovery` mechanism exists**.
- There is **no spare rootfs slot** (p7 is swap, not an A/B slot), and **no `updateEngine`** on the S50 (that is an S30/S30P mechanism).

### 3.3 Boot chain and secure boot — NOT enforced (confirmed on hardware, 2026-12-02)
- `boot` (p3), `recovery` (p4) and `uboot` (p1) are FIT images built from a template with `sha256,rsa2048` signature nodes (`key-name-hint = "dev"`), but **none carries a signature `value`: they are unsigned**. U-Boot's control DTB has **no `/signature` key node**, and the BootROM-loaded idblock has **no signature data**. The unit boots this unsigned chain, so the OTP secure-boot fuse is almost certainly **not** burned. U-Boot does contain Rockchip's OTP-driven verified-boot code and references `secure_otp@0xff5d0000`, so enforcement would begin only if that fuse were ever burned (irreversible; never do it).
- The enforcement fuse itself is *not readable from Linux* (it lives in the secure OTP region, not the Linux-exposed `ff5c0000.otp`). **Confirmed 2026-12-02 by a boot test:** a modified, unsigned `boot.img` (a same-length bootargs edit in both DTB copies, hashes recomputed) booted normally from p3, and the edit appeared in `/proc/cmdline`. No signature is required (whether U-Boot enforces the per-image sha256 hashes was not tested; keep them correct). The kernel payload itself was not changed in that test; the M2 boot probe (2026-12-02) then booted a different, from-source kernel, which confirms that case too. Stock `boot` was then restored. Evidence: `docs/validation/secure-boot.md`.

### 3.4 Drivers and openness
- ZWO's own kernel modules — `eaf.ko`, `pwrled_gpio.ko`, `zwo-beeper.ko`, `pwm_gpio.ko`, `raw_image_cache.ko` — all declare **GPL**. Others are GPL/BSD/MIT (`video_rkisp.ko`, `phy-rockchip-mipi-rx.ko` dual BSD/GPL; `galcore` MIT/GPL). ⇒ GPL source requests to ZWO are legitimate, and reimplementation is unobstructed. No source for ZWO's own modules is public (checked 2026-12-02), so the open drivers are written from clean-room specs (`docs/specs/drivers/`, A2).
- **The one unavoidable exception (accepted):** RV1126 boots through a **closed Rockchip DRAM-init/TPL blob on the main CPU** (and possibly a TEE). There is no open replacement for this part on this SoC. This is treated like the Wi-Fi firmware blob: documented honestly, everything above it open. (Owner decision, 2026-11-13.)
- **Kernel baseline and destination (2026-12-02).** Stock is Linux 4.19.111, very likely built from Firefly's public `rv1126_rv1109/linux_release_v2.2.5e` tree, but ZWO's own drivers (`eaf`, `pwm_gpio`, `pwrled_gpio`, `zwo-beeper`, ZWO's `imx462` revision) have **no public source** (`docs/validation/kernel-source.md`). The **first** from-source kernel is that 4.19.111 tree, because only a matching 4.19.111 can load ZWO's binary modules unchanged (WiFi, focuser, camera). The **destination** kernel is Rockchip's `develop-6.1`: it has full RV1126 support (`rv1126.dtsi`, `rv1126_defconfig`, `rkcif`, `rkisp` v2x, `rkispp`, `rknpu`). It has no `imx462` and none of ZWO's drivers; those are ported from the clean-room specs in `docs/specs/drivers/`. Mainline is a longer-term aim: it boots RV1126 boards, but its `rkcif`/`rkisp1` do not cover the RV1126 camera pipeline (checked 2026-12-02). Toolchains: GCC 6.5 (period-correct; the Linaro 6.3.1 stock used is no longer downloadable) and GCC 13 / Clang 18 (`tools/kernel/`).
- The **S50 appears to use a mostly-raw capture path** — its update set ships only `imx462.ko` + `video_rkcif.ko`, with no `video_rkisp`/`librkaiq` — which (if confirmed) makes the S50 the *easiest* model to reach fully-open capture parity. *Inferred; verify during M1/M3.*

### 3.5 The recovery lifeline — PROVEN via Maskrom (corrected 2026-12-02)
- The **USB-C port carries the SoC's USB OTG data lines.** Confirmed two ways: the running device presents a USB **mass-storage gadget** over USB-C (`"Linux 4.19.111 with dwc3-gadget"`), and `reboot loader` drops it into Rockchip **rockusb download mode**, enumerating on the host as **`0x2207:0x110B` ("Rockchip / USB download gadget")**.
- **Correction (validated 2026-11-14 / 2026-12-02):** U-Boot's rockusb mode (`reboot loader`, or the bottom reset button at power-on) can only address the **first 32 MiB** of the eMMC; past that it silently returns `0xCC` with a success code. It is **not** a full-device flashing channel on its own. (The earlier "round-trip validated" claim covered only enter → power-cycle → clean boot, not reading or writing past 32 MiB.)
- **The working channel is Maskrom, reached by software, no case opening:** reset button + USB (battery out) → U-Boot rockusb → `rkdeveloptool rd 3` → BootROM **Maskrom** (still PID `0x110b`; only `ld`'s `Loader`/`Maskrom` word tells them apart) → `rkdeveloptool db rv1126_loader_v1.16.111.bin` (RAM only). Bare Maskrom refuses `rl`/`wl`; after `db`, the whole eMMC is reachable. Validated on hardware: a full 122,159,104-sector dump SHA-256-matched every system partition of the SSH golden bundle, and a `wl` round-trip on `misc` read back exactly and booted cleanly. See `docs/validation/backup-recovery-validation.md`.
- **Consequence / rule:** as long as **stock U-Boot (`p1`) is never overwritten**, the owner can reach a full-device PC-flashable mode over USB-C at will — **no case-opening required** — and restore `boot`/`rootfs`/config from a backup. This is the floor under G4. **Rehearsed 2026-12-02:** `rootfs` deliberately broken (no boot), restored with `freestar-restore --via usb --offline`, read back identical, booted, and on-device sha256 identical.
- **If `p1`/U-Boot itself is damaged**, the `rd 3` route is gone (it needs U-Boot's rockusb). The BootROM should then fall into Maskrom on its own (standard Rockchip behaviour, not tested here); a U-Boot that is corrupt but still half-runs may need the PCB Maskrom test point instead. This remains the open question for M4.

### 3.6 Other constraints discovered
- **`rc.local` self-heals, hostile to repartitioning:** on every boot it `mkswap`s p7 if not swap, `mkfs.ext4`s p5 (restoring config from `/etc/zwo/pi.tgz`), and `mkfs.exfat`s p8 if not exFAT. Any carved partition will be "healed" (wiped) by stock on next boot unless `rc.local` is neutered. ⇒ no naive A/B via repurposing p7.
- **No `kexec`** (kernel lacks it; `/proc/config.gz` absent) — so "develop the kernel with zero flash writes via kexec" is unavailable. Kernel work goes through flashing `boot` (p3), recoverable over USB-C.
- **A serial console exists** (`console=ttyFIQ0`, earlycon `0xff570000`) but is **not** on USB-C; it is on internal pads. Not required for the roadmap (USB-C download mode covers recovery and custom boot), but it is the only way to *watch* the boot log / U-Boot secure-boot messages.
- **The stock OTA updater runs only signed packages** *(corrected 2026-12-04; this bullet previously said the opposite).* An upload named `….sign` is a bzip2 tar followed by a 128-byte RSA-1024/SHA-1 signature, checked with `openssl dgst -sha1 -verify` against ZWO's public key; only if that passes does `run_update_pack.sh` unpack it and run its `update_package.sh` as root. Any other upload completes but is never run. The matching private key was extracted from the app, so an owner can still sign a package. Source: `seestar-api-research/docs/firmware/v3.2.0_7.75/zwoair_updater.md` and `docs/creating-signed-iscope.md`. Freestar uses this channel only for a one-time bootstrap, then its own key ([`2026-12-04-userspace-os-design.md`](2026-12-04-userspace-os-design.md) §7). *(S50 OTA packages are dpkg + kernel-module swaps; from app v3.3.1 they also flash U-Boot and `boot` with `updateEngine`.)*
- **Client verification key:** the device verifies the app's signed 4700 challenge using a **public** key (shippable, not a secret). Firmware 9.75 adds a specified key-envelope "secure-communication" layer. Supporting the stock app on the LAN therefore requires no ZWO secret.

### 3.7 Model matrix and portability (D8 / G7)

The family splits into two architectures and three capture-pipeline tiers. The stock `zwoair_imager` is already *one binary per architecture* that picks its model at runtime from `/proc/device-tree/model`; Freestar follows the same pattern behind a hardware-abstraction boundary. Facts below are READ from the 7.32 (S50, validated on device) and 9.75 (32-bit `iscope` + 64-bit `iscope_64`) firmware; non-S50 specifics are *unvalidated on hardware*.

| Model | Arch | ISP / capture | NPU (`rknn`) reliance | OTA / recovery mechanism | Validation |
|---|---|---|---|---|---|
| **S50** | RV1126, 32-bit armhf | **Raw-ish** (`rkcif`, imx462); **no `librkaiq`** | low | dpkg + `.ko` swap; USB-C rockusb lifeline **proven** | **On device ✓** |
| **S30** | RV1126, 32-bit armhf | **Full ISP + `librkaiq`** (`video_rkisp`/`ispp`, gc2083/imx662) | medium | `updateEngine` full-image OTA + recovery partition | firmware+spec only |
| **S30 Pro** | **64-bit aarch64** ("1126bp"-class) | Full ISP + newer sensors (imx585/586, VCM AF) | **high** — large `rknn2` model set | `updateEngine` full-image OTA + recovery partition | firmware+spec only |
| **S50 Pro** | **64-bit aarch64** | Full ISP + imx585 | **high** — `rknn2` model set | `updateEngine` full-image OTA + recovery partition | firmware+spec only |

Portability consequences the plan must carry:
- **Dual-arch build** (armhf + aarch64); the emulator oracle must run the 64-bit `zwoair_imager` under `qemu-aarch64` as well as the 32-bit one.
- **Per-model profiles** for: sensor/ISP path, partition map, OTA channel (dpkg-swap vs. `updateEngine` full-image), and recovery entry. The S50 partition/recovery map (§3.2/§3.5) is the only one *validated*; the others must be mapped on real hardware before their transition/backup/restore is trusted.
- **The hardest openness problem lives on the Pro models (and S30):** their imaging quality/features lean on the proprietary **ISP tuning (`librkaiq`) and a substantial on-NPU AI model set** (denoise, star removal, sky segmentation, object detection). "Design the blobs out" (G3) here means open **reimplementation** of learned/tuned components — a real ML/ISP effort — governed by A4 (match the result; document per-model limits) and staged via D1 (M1 may bridge to stock; open pipeline at M3). The S50's raw path is deliberately the first target because it sidesteps this.
- **The USB-C download-mode lifeline** (§3.5) is proven only on the S50's RV1126. The 64-bit SoC's maskrom/rockusb path is expected to be analogous Rockchip behavior but is **unverified**, and the exact Pro silicon is unresolved — both are M0/M2 verification items per model.

---

## 4. Architecture of Freestar

Three conceptual layers, replaced from the top down:

1. **Application layer (the brain).** Open daemons that reproduce the stock behavior on the existing ports — the equivalent of `zwoair_imager`, `zwoair_guider`, `zwoair_file_server`, `zwoair_updater` — **written clean-room from `seestar-spec`.** This is where parity (G1/G2) is delivered and where nearly all the owner-visible value lives.
2. **Kernel + drivers.** The Linux kernel (4.19.111 BSP initially, newer later) and all device drivers — sensor (`imx462`), capture (`rkcif`), focuser (`eaf`), filter wheel, LED/beeper, Wi-Fi — built from source (Rockchip BSP + mainline, patched). The **camera pipeline captures raw sensor frames via the GPL capture path and runs an open processing/stacking pipeline — `librkaiq` is designed out, not reimplemented.**
3. **Bootloader + boot chain.** U-Boot and the Rockchip boot images, owned last, and only after BootROM-level recovery is proven.

### The parity contract and the oracle
- **Contract:** `seestar-spec` is a **behavioral specification**, not merely a name catalog (A1): prose chapters give sequencing/state (e.g. goto → solve → stack), error semantics, and per-channel reply framing for the image/file/video sockets; the catalog carries full JSON Schemas and side-effect tiers per method/event; and the **mount-head serial command set** is specified too. So M1 builds against an existing contract rather than discovering one. If Freestar satisfies the spec at the pinned baseline (D3), existing clients cannot tell the difference. *Device-internal hardware interfaces not visible on the wire (focuser, filter wheel, heater, battery) come from the clean-room driver specs in `docs/specs/drivers/` (A2), inside the clean-room boundary (D4).*
- **Oracle:** the `seestar_alp` **emulator**, which runs the *real* `zwoair_imager` binary under QEMU with hardware stubbed. Freestar daemons can be diffed against the genuine binary's responses to the same client — an automatable parity test (A4), in addition to testing against the real device and the stock app.

---

## 5. Constraints (summary)

| # | Constraint | Impact |
|---|---|---|
| C1 | Secure-boot enforcement: **resolved, not enforced** (§3.3; modified unsigned `boot.img` booted, 2026-12-02) | Owning the kernel (M2) is unblocked; the bootloader (M4) remains gated only on recovery for a broken U-Boot (R2) |
| C2 | Closed DRAM-init/TPL (+ maybe TEE) on main CPU (§3.4) | Accepted exception to "all source"; documented, not a blocker |
| C3 | `rc.local` self-heal / reformat (§3.6) | Rules out naive repartitioning; stock boot scripts must be neutered before owning rootfs |
| C4 | No kexec (§3.6) | Kernel iteration requires flashing `boot`, recovered over USB-C |
| C5 | Never overwrite `uboot` (p1) until BootROM recovery proven | Preserves the USB-C recovery lifeline; makes M1–M3 brick-safe |
| C6 | Clean-room only (AG1) | No shipped code derived from decompilation |

---

## 6. Transition: how a device becomes a Freestar device

Install channels, all validated as available:
- **SSH as a sudo user** (already provisioned on the test device) — the primary development/install path; lay down files, swap the service launcher, flash partitions.
- **The stock OTA updater's unsigned path** (ports 4350/4361) — a packaged install that needs no ZWO key and mirrors how stock is reinstalled. Useful for a one-command installer and for users who won't use SSH.
- **USB-C rockusb download mode** (`reboot loader` + `rkdeveloptool`) — for writing partitions (`boot`, `rootfs`) and for recovery.

**Reversibility principle:** early milestones never cross a one-way door. The userspace milestone (M1) is a launcher swap — stock binaries remain on disk and a flip restores them. Kernel/rootfs milestones (M2/M3) write partitions but keep stock U-Boot and a full backup, so USB-C reflash restores stock. Only M4 (bootloader) crosses a door that requires BootROM-level recovery, and it is gated on proving that recovery first.

---

## 7. Recovery and backup/restore (G4, G5)

### 7.1 Backup/restore as milestone zero
Before *any* modification, Freestar ships a **backup/restore toolkit** the owner runs from their own machine. This is the personal "factory image."

- **`freestar-backup`** — over SSH (root ro ⇒ consistent snapshot), image every system partition **p1–p7** plus the **GPT** and the **raw region before p1** (idbloader/loader area), and separately capture the **device-unique data** that no generic image can recreate: `/boot/zwoair_license`, `/boot/ASIAIR_Config.txt`, and the `p5` config contents. The 51 GB exFAT data partition (p8) is captured optionally/separately (it's user images, not system state). Expected system footprint ≈ **8 GB** to the host.
- **`freestar-restore`** — write images back, preferring the **USB-C Maskrom channel** (`rd 3` + `db`; works even on a non-booting device; never plain rockusb, which is 32 MiB-capped) with SSH `dd` as an alternative for individual partitions on a live device. Supports full restore (back to the captured factory state) or selective restore (e.g. just `boot` or just `rootfs`).

### 7.2 The recovery ladder (worst-case floors)
1. **Reversible config/launcher flip** (M1) — undo userspace changes in place.
2. **Selective partition restore over SSH** — reflash `boot`/`rootfs` from backup on a device that still boots.
3. **USB-C Maskrom restore** (PROVEN, including a real brick recovery of `rootfs`) — reset button + USB → rockusb → `rd 3` → Maskrom → `db` loader → `rkdeveloptool wl` any/all partitions, even if Linux won't boot. **This is the floor for all milestones that leave `uboot` intact (M0–M3).** Plain rockusb (`reboot loader`) is *not* this floor: it is 32 MiB-capped.
4. **BootROM Maskrom with a damaged `uboot`** — the floor if `uboot` itself is ever corrupted (M4). The `rd 3` route needs a working U-Boot, so this relies on the BootROM auto-entering Maskrom (expected, untested) or the PCB test point. *Confirm before M4 proceeds.*

---

## 8. Staged roadmap

The **release bar** is the fully-open stack *where the hardware permits it* (D2: a hybrid end-state is acceptable if secure boot is enforced). The **development order** is chosen for brick-safety: each milestone is independently useful and recoverable, and the riskiest work comes last behind proven recovery.

**The astro-compute workstream (cross-cutting).** Live stacking, plate-solving, and autofocus are the single largest body of work in the project, and they are *not* a single milestone — they are a workstream that spans M1→M3. Per D1, M1 reaches parity by driving the **stock** astro libraries on disk through the clean-room daemons (an interim bridge, not yet open); the **open reimplementation** of that pipeline is delivered at M3 (A4 governs its acceptance). This is why M1 is genuinely the easy, low-risk milestone and M3 carries the hard compute.

**Model tracks (D8/G7/A6).** The milestones below describe the **S50** vehicle, which leads because it is on-hand and its capture path is raw-ish (§3.7). Each other model is a **parallel track that re-runs M0→M3 against its own profile**, gated on hardware access: (a) a one-time **64-bit port** (aarch64 build + emulator-under-`qemu-aarch64` oracle) shared by the Pro models; (b) **per-model device bring-up** — map the partition/OTA/recovery layout (non-S50 models use `updateEngine` full-image OTA with a recovery partition, a different M0/M2 shape) and verify the USB-C lifeline on real silicon; (c) the **ISP/NPU open-pipeline** work (M3) is heaviest on S30/Pro. Until a model is exercised on real hardware it is tracked as *implemented, unvalidated*, never *supported*.

- **M0 — Backup/restore + full-restore validation.** Build §7.1 tooling and *prove a device can be returned to captured-factory state from the owner's own image.* Nothing else starts until this works. Deliverables: `freestar-backup`, `freestar-restore`, a validated golden image of the test S50.
- **M1 — Open userspace, stock kernel (the first "it's mine and it works" release).** Clean-room daemons from `seestar-spec` reproducing control/guider/files/video/discovery/updater behavior on the existing ports, launched in place of stock via a reversible launcher swap. May bridge to the stock astro libraries to hit parity (D1). The updater refuses genuine ZWO OTAs (A3). Validated three ways: against the emulator oracle, against the real device, and with **both the stock app (LAN) and open clients** at the pinned baseline (D3). **Zero brick risk.** *(Because this ships to a real user — at least the owner — it needs a usable installer and version handling even though the public open release is later.)*
- **M2 — Own the kernel + core drivers.** Build the kernel and sensor/capture/focuser/etc. drivers from source; boot by flashing `boot` (p3). Two steps (§3.4): first boot the public 4.19.111 tree with ZWO's binary modules (`docs/superpowers/plans/2026-12-02-m2-kernel-boot-probe.md`), then move to Rockchip `develop-6.1` with open drivers written from the clean-room specs. **Step 1 done 2026-12-02:** a from-source 4.19.111 kernel (GCC 6.5, config reconstructed to match stock's built-ins) booted from p3 with ZWO's DTB and binary modules. All 21 modules loaded, the camera's media topology (`media-ctl -p`) was identical to stock's (imaging itself not tested), and the ASIAIR services ran (`docs/validation/kernel-source.md`). Stock `boot` was then restored. **C1 resolved 2026-12-02: secure boot is not enforced** (a modified unsigned `boot.img` booted). The experiment was originally planned as an unsigned test image in **`recovery`** with a one-time recovery boot. Revised 2026-12-02: the stock images turned out to be unsigned already, and restoring `boot` over USB Maskrom is proven (§3.5), so the test flashes a minimally modified unsigned **`boot`** directly. That is observable over SSH, and a failed boot is undone by the proven USB restore. If U-Boot accepts it, secure boot is not enforced (own the kernel freely); if it refuses, secure boot is enforced and the project settles into the **hybrid end-state (D2)**: stock-signed kernel, open out-of-tree modules, open rootfs/userspace. Recovery = USB-C reflash. **Result: U-Boot accepted it.** **Open misc drivers, 2026-12-02:** clean-room GPL-2.0 replacements for `pwrled_gpio`, `eaf` and `pwm_gpio` (`drivers/zwo/`) passed their conformance tests and an A/B against stock in runtime swaps on the stock kernel; stock still loads at boot (`docs/validation/open-drivers.md`).
- **M3 — Own the full rootfs + open capture/compute pipeline.** Replace `rootfs` (p6) with a from-source userland; raw capture via `rkcif` feeding the **open** processing/stacking/solve/autofocus pipeline that retires the M1 stock-library bridge (no `librkaiq`/`rknn`); neuter stock `rc.local` self-heal (C3). Acceptance per A4. Recovery = USB-C reflash. This is the first **fully-open** release and the public-open candidate (D5).
- **M4 — Own the bootloader (last, gated, optional).** Replace U-Boot (p1) only **after** BootROM/Maskrom recovery is proven *for a broken U-Boot* (R2 (b)) and its access path established — and only if secure boot is unenforced (else D2 makes this best-effort/skipped). This is the only stage that can truly brick; it does not proceed otherwise.

---

## 9. Risks and open questions

- **R1 (highest) — Secure-boot enforcement (C1).** The enable bit is an OTP fuse: **one-time programmable and irreversible**, so if ZWO burned it, it *cannot be disabled* — and the boot-signing key is RSA-2048, held only by ZWO. (Note: the private key extracted from the APK is a *different* key — RSA-1024, for the TCP 4700 client-auth challenge; its modulus appears nowhere in the boot chain. It helps client compatibility, not booting.) If enforced, owning the kernel/bootloader is impossible; the project settles into the accepted hybrid end-state (D2). **Resolved 2026-12-02: not enforced.** Static inspection found the whole stock chain unsigned (no signature values, no U-Boot key node, unsigned idblock), and a modified unsigned `boot.img` booted on the unit (`docs/validation/secure-boot.md`). The hybrid end-state (D2) is not needed for the kernel; userspace freedom (M1) and raw-capture openness are unaffected regardless. Never run OTP-burning commands: burning the fuse now would also enforce signing from then on, and could lock USB download mode to signed loaders, weakening *bootloader-level* recovery only.
- **R2 — BootROM (Maskrom) recovery: confirmed on our unit while U-Boot is intact; open for a damaged U-Boot.** Confirmed 2026-12-02: reset button + USB → rockusb → `rkdeveloptool rd 3` → Maskrom → `db` loader, no case opening. Full-eMMC `rl` matched the SSH golden bundle (GPT included), and a `wl` round-trip on `misc` verified. The cgobat/canOPENER claim that bare Maskrom `rl`/`wl` work without a loader is **false** here, and the RV1126 Maskrom PID is `0x110b`, not `0x350a`. A deliberately broken `rootfs` was recovered this way with the repo tool and booted (2026-12-02). This settles the never-brick floor for M0–M3. Still open (M4 only): how Maskrom is reached if U-Boot itself is broken (BootROM auto-entry or the PCB test point, both untested).
- **R3 — Open imaging parity on the ISP/NPU-heavy models (now in scope).** S30 and the 64-bit Pros depend on proprietary ISP tuning (`librkaiq`) and a substantial on-NPU AI model set (denoise, star removal, sky segmentation, detection). Open *reimplementation* to meet AG4 is a genuine ML/ISP research effort — the largest technical risk in the multi-model goal. Mitigation: S50 (raw path) ships first; D1 allows an interim stock-library bridge; A4 permits documented per-model limitations rather than silent degradation. This is no longer deferred (D8) but is explicitly the hard, later part.
- **R8 — Validation gap: no hardware for S30/S30 Pro/S50 Pro.** Those models are developed from firmware + spec + emulator only; partition maps, the USB-C recovery lifeline, and on-device parity are unverified. A wrong guess about a non-S50 partition/recovery layout could brick a unit we can't test first. Mitigation: A6 (no "supported" claim without on-device validation), acquire/borrow units or recruit community testers before any write-path work on a given model.
- **R9 — 64-bit Pro SoC identity unresolved.** The 64-bit platform is labelled "1126bp"/aarch64 but the exact silicon (and whether its maskrom/rockusb download mode matches the S50's RV1126) is not established. Affects the kernel/BSP choice and the recovery lifeline for those models. Mitigation: resolve during the 64-bit port bring-up on real hardware.
- **R4 — GPL source availability.** ZWO's modules declare GPL; actual source provisioning (vs. reimplementation from scratch) depends on a source request being honored. Reimplementation is the fallback.
- **R5 — Recovery-partition behavior (p4) unverified** as an *automatic* fallback. Not relied upon; USB-C is the trusted channel.
- **R6 — Clean-room governance.** Keeping shipped code provably free of decompilation-derived material requires explicit process discipline given the decompiled corpus exists in adjacent repos. Posture set by D4 (spec/GPL-source boundary, provenance documented); if the project later wants the strongest legal footing, it can escalate to a two-person firewall as contributors arrive.
- **R7 — Single test device.** Only one S50 is available. The M2 secure-boot experiment and first full backup/restore carry first-time risk; a second unit is recommended before those steps (A5).

---

## 10. What is left to the builder (plan stage)

Decisions intentionally deferred to the implementation plan:
- Daemon implementation language(s) and process/architecture, and how closely to mirror vs. cleanly re-architect the stock process split.
- Build system for the OS image (Buildroot / Yocto / Armbian-derived vs. staying Debian-based and replacing selectively).
- Packaging/installer format and whether the first installer uses SSH or the OTA channel.
- Test harness: concrete wiring of the emulator-oracle diff into CI, and the on-device conformance suite.
- Repo/licensing specifics (license choice consistent with GPL kernel work; contributor + clean-room policy docs).
- Exact backup/restore tool implementation (language, `rkdeveloptool` packaging for end users, image format/compression).
- The hardware-abstraction boundary (G7): how model/arch detection and per-model profiles (sensor/ISP path, partition map, OTA channel, recovery entry) are structured in the codebase.
- The 64-bit (aarch64) port: toolchain, kernel/BSP selection for the Pro silicon (pending R9), and running the 64-bit `zwoair_imager` oracle under `qemu-aarch64`.
- Per-model device bring-up order and how community testers are brought into validation (A6/R8).

---

## Appendix A — Source material
- **`seestar-spec`** — clean-room protocol specification; the parity contract.
- **`seestar_alp`** — Alpaca/INDI client and the QEMU **emulator** (parity oracle).
- **`seestar-api-research`** — tooling: OTA installer (`install_firmware.py`), SSH provisioning (`setup_ssh_key.py`), firmware extraction/decompilation (understanding only).
- **Unpacked firmware** (`firmware/unpacked/*`) — update scripts and decompiled binaries, for understanding only (not for shipped code).
- **Live S50** — `bguthro@seestar.local`, the validation device.
