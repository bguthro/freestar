# Secure-boot enforcement — Seestar S50

Design question **C1 / R1**: is the RV1126 boot chain enforcing signatures (OTP
secure-boot fuse burned with ZWO's key), or can we boot our own kernel?
Newest results first.

## Current status (updated 2026-12-02)

**Very likely not enforced** (strong static inference; not yet confirmed by a
boot test). Every stage of the stock boot chain is **unsigned**, and the unit
boots it. The confirming on-device test is planned in
[`docs/superpowers/plans/2026-12-02-secure-boot-confirmation-test.md`](../superpowers/plans/2026-12-02-secure-boot-confirmation-test.md).

| stage | what we found | enforced? |
|---|---|---|
| BootROM → idblock (preamble sector 64) | legacy RC4-scrambled header (`0x0FF0AA55`); reserved sectors 2–3 all zero, so no signature data | a burned fuse would reject an unsigned loader; this one boots → **no** |
| idblock/SPL → `uboot.img` (FIT: U-Boot, OP-TEE, U-Boot dtb) | config `signature` node (`sha256,rsa2048`, key `dev`) with **no `value`** | loaded anyway → **no** |
| U-Boot control DTB | **no `/signature` node**: no public key to verify with | U-Boot has no key to require |
| U-Boot → `boot.img` / `recovery.img` (FIT: fdt, kernel, resource [, ramdisk]) | same unsigned template (`rsa2048`, `padding = pss`, key `dev`, **no `value`**); per-image sha256 only | stock kernel boots → **no** |
| U-Boot code | contains Rockchip verified-boot support (`## Verified-boot: %d`, `FIT: %ssigned, %sconf required`, `Can't read verified-boot flag`) reading a flag from OTP | the mechanism exists; it would bite only if the fuse were burned |
| running Linux | `/proc/cmdline` and `/chosen` carry no verified-boot state (no `androidboot.verifiedbootstate`) | consistent with **no** |

**What this means:** we can very likely boot a kernel we build, packaged as a FIT
like the stock `boot.img` with correct per-image sha256 hashes. No signing key
is needed.

**Hazard to avoid:** U-Boot includes OTP/fuse code. Never run anything that
writes the secure-boot fuse or a key hash to OTP. That is irreversible and
would lock the unit to signed images.

**Not yet observed:** U-Boot's `## Verified-boot: 0/1` line (the console is
on internal pads, not USB-C), and an actual boot of a modified image.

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
