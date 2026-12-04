# Secure-boot enforcement — Seestar S50

Design question **C1 / R1**: is the RV1126 boot chain enforcing signatures (OTP
secure-boot fuse burned with ZWO's key), or can we boot our own kernel?
Newest results first.

## Current status (updated 2026-12-02)

**Not enforced: confirmed on hardware.** A modified, unsigned `boot.img`
(a same-length bootargs edit, hashes recomputed) booted normally from `boot`
(p3), and the edit showed up in `/proc/cmdline`. No signature is required.
We did not test whether U-Boot rejects an image with a *wrong* sha256, so
always recompute the hashes. The test changed the DTB and `resource`, not the
kernel payload. Nothing in the chain treats the kernel differently, so a
self-built kernel packaged as a FIT like the stock `boot.img`, with correct
hashes and no signing key, should boot. The first M2 kernel boot will confirm
it. Stock
`boot` has been restored. Details:
[boot test](#2026-12-02--modified-bootimg-boot-test--pass).

The static evidence behind this, stage by stage:

| stage | what we found | enforced? |
|---|---|---|
| BootROM → idblock (preamble sector 64) | legacy RC4-scrambled header (`0x0FF0AA55`); reserved sectors 2–3 all zero, so no signature data | a burned fuse would reject an unsigned loader; this one boots → **no** |
| idblock/SPL → `uboot.img` (FIT: U-Boot, OP-TEE, U-Boot dtb) | config `signature` node (`sha256,rsa2048`, key `dev`) with **no `value`** | loaded anyway → **no** |
| U-Boot control DTB | **no `/signature` node**: no public key to verify with | U-Boot has no key to require |
| U-Boot → `boot.img` / `recovery.img` (FIT: fdt, kernel, resource [, ramdisk]) | same unsigned template (`rsa2048`, `padding = pss`, key `dev`, **no `value`**); per-image sha256 only | stock kernel boots → **no** |
| U-Boot code | contains Rockchip verified-boot support (`## Verified-boot: %d`, `FIT: %ssigned, %sconf required`, `Can't read verified-boot flag`) reading a flag from OTP | the mechanism exists; it would bite only if the fuse were burned |
| running Linux | `/proc/cmdline` and `/chosen` carry no verified-boot state (no `androidboot.verifiedbootstate`) | consistent with **no** |

**What this means:** a kernel we build should boot, packaged as a FIT
like the stock `boot.img` with correct per-image sha256 hashes. No signing key
is needed.

**Hazard to avoid:** U-Boot includes OTP/fuse code. Never run anything that
writes the secure-boot fuse or a key hash to OTP. That is irreversible and
would lock the unit to signed images.

**Not observed:** U-Boot's `## Verified-boot: 0/1` line (the console is on
internal pads, not USB-C). The boot test makes it unnecessary for C1.

## 2026-12-02 — modified `boot.img` boot test — PASS

Plan: [`docs/superpowers/plans/2026-12-02-secure-boot-confirmation-test.md`](../superpowers/plans/2026-12-02-secure-boot-confirmation-test.md).
Tool: `python -m freestar_recovery.bootimage` (`tools/freestar_recovery/bootimage.py`).

**Image.** From the stock `boot.img` (sha256 `b61262ba5b910857889b9081378fca3209e330289b815a76213f84489e11dc8c`,
2026-11-14 bundle) `bootimage patch` changed `earlycon=uart8250,mmio32,0xff570000`
to `…0xFF570000` (the same address, so a harmless change) in the FIT `fdt` and in
the RSCE `rk-kernel.dtb`. It then rewrote that entry's SHA-1 and the FIT sha256
of `fdt` and `resource`. Result sha256
`1651d61dd91fee15708e4b5372c8d9ac3455d1ac04cc9dde60890be8a6ec5445`, and
`bootimage verify` passes. It differs from stock in exactly 88 bytes:
two 32-byte FIT hash values (0x140, 0x2e8), 2 marker bytes in `fdt` (0x13a93),
the 20-byte RSCE SHA-1 (0x67aae0), and 2 marker bytes in the resource DTB
(0x68e293). The signature nodes were left as they were (no `value`).

**Run** (scope on battery, USB-C attached, booted normally):

1. Pre-flight: `/proc/cmdline` had `0xff570000`; p3 (`/dev/mmcblk0p3`, PARTUUID
   `43784a32-…`) matched stock.
2. `dd` of the test image to p3 over SSH; the read-back sha256 matched `1651d61d…`.
3. Reboot. SSH was back after about 25 s, with uptime 0 min.
4. **Observed:** `/proc/cmdline`, `/proc/device-tree/chosen/bootargs` and the
   kernel's `Kernel command line:` dmesg line all contain
   `earlycon=uart8250,mmio32,0xFF570000`. `androidboot.mode=normal`, root
   `/dev/mmcblk0p6`, and p3 still held the test image, so this was the normal
   boot path running the modified image, not a fallback to `recovery`.
5. Restored stock with `freestar-restore --targets boot` over SSH. p3 sha256
   = `b61262ba…`, then a reboot; `/proc/cmdline` is identical to the pre-test
   line.

**Conclusion:** U-Boot loaded and booted a `boot.img` whose contents differ
from anything ZWO built, with no signature. Secure boot (C1/R1) is **not
enforced** on this unit. Owning the kernel (M2) is unblocked.

## 2026-12-02 — static inspection

Read-only, from the 2026-11-14 SSH golden bundle (images streamed from the NAS
and each SHA-256-checked against `manifest.json`), plus read-only queries of
the running unit over SSH.

### FIT images

All three boot partitions are FITs with **external data** (a small FDT header
followed by the image payloads at `data-position`). Built 2023-09-20 (FIT
`timestamp`), within about a minute of each other.

- **`uboot.img`** (`FIT Image with U-Boot/OP-TEE/MCU`): images `uboot`
  (gzip, @0xe00), `optee` (gzip, @0x5b400), `fdt` (U-Boot dtb, @0x8ea00); each
  has `hash` (sha256) and a Rockchip `digest` node. `configurations/conf`
  (`rv1126-evb`): `rollback-index` empty;
  `signature { algo = "sha256,rsa2048"; key-name-hint = "dev"; sign-images =
  "fdt", "firmware", "loadables"; }`, **no `value`**.
- **`boot.img`**: images `fdt` (@0x800, 0x1abe9 B), `kernel` (@0x1b400,
  0x65f378 B, `compression = none`), `resource` (@0x67a800, 0x24000 B), each
  with a sha256 `hash`. `conf/signature { algo = "sha256,rsa2048"; padding =
  "pss"; key-name-hint = "dev"; sign-images = "fdt", "kernel", "multi"; }`,
  **no `value`**.
- **`recovery.img`**: the same `fdt` and `kernel` (identical hashes to
  `boot.img`) plus a `ramdisk` (0x6a057c B) and `resource`; the same unsigned
  signature template.

A signed FIT carries the RSA signature in `signature/value`. Its absence on
every image means they were built from a template that declares a signature
but never signed (`mkimage` without `-k`). The `dev` key name is the
Rockchip SDK default.

### U-Boot

- The control DTB (the `fdt` image in `uboot.img`) has **no `/signature`
  node**, so no public key is embedded for FIT verification. It does declare
  `secure_otp@0xff5d0000` (`rockchip,rv1126-secure-otp`, `secure_conf =
  <0xfe0a0008>`).
- The decompressed U-Boot binary contains Rockchip's verified-boot and OTP code
  (strings above, plus `rockchip_rv1126_otp_read`, `rsa_mod_exp`,
  `fuse at-rsa-perm-attr`, `bootavb …`).

### idblock (BootROM's first load)

Preamble sector 64: RC4-scrambled legacy idblock. Sector 0 decodes to tag
`0x0FF0AA55`, `rc4flag=1`, bootcode offsets 4/4, data size 72, code size 352.
Sector 1 is chip info. Sectors 2 and 3 decode to **all zeros**, so there is no
signature or key material in the header.

### `boot.img` details needed to build a modified image

- The FIT `fdt` image and `resource`'s `rk-kernel.dtb` entry are
  **byte-identical** (sha256 `70be2f84…`). The DTB the kernel receives
  (`/sys/firmware/fdt`) is this DTB plus U-Boot's run-time fixups, so a test
  marker must go in **both** copies.
- `resource` is an `RSCE` image: 512-byte `ENTR` records (`rk-kernel.dtb` @
  block 4, `logo.bmp` @218, `logo_kernel.bmp` @244), each with a **SHA-1 of its
  data at entry offset +224**. Changing the DTB means updating that SHA-1 and
  then the FIT's sha256 for both `fdt` and `resource`.
- The DTB's `/chosen/bootargs` (`earlycon=uart8250,mmio32,0xff570000
  console=ttyFIQ0 root=PARTUUID=… rootfstype=ext4 ro rootwait
  snd_aloop.index=7`) reaches `/proc/cmdline`, with U-Boot prepending its own
  arguments, so a bootargs edit is observable from Linux.
