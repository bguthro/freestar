# RV1126 USB loader

`build-rv1126-loader.sh` rebuilds `rv1126_loader_v1.16.111.bin`, the loader
that `freestar-backup --via usb` and `freestar-restore --via usb` need as
`--loader`.

## What it is for

A Seestar S50 in **Maskrom** (the SoC's built-in USB mode) won't read or
write its eMMC until this loader has been downloaded into its RAM with
`rkdeveloptool db`. The tools do that for you. **It writes nothing to
flash**, and it's gone at the next power-off.

U-Boot's own USB mode (`rkdeveloptool ld` says `Loader`) is no substitute.
It can't address past 32 MiB, and it silently returns `0xCC` beyond that
(`docs/validation/backup-recovery-validation.md`).

## Building it

    tools/loader/build-rv1126-loader.sh ~/freestar-loader

Needs `git`, `rkdeveloptool`, `python3`, and `shasum` (macOS) or `sha256sum`
(Linux). It:

1. fetches only the four files it needs from Rockchip's public
   [`rkbin`](https://github.com/rockchip-linux/rkbin), at commit
   `affd78ce1a445b04ef143761b3164b7eeb740fc6`:
   - `RKBOOT/RV1126MINIALL.ini`;
   - `rv1126_ddr_924MHz_v1.16.bin`;
   - `rv1126_usbplug_v1.24.bin`;
   - `rv1126_spl_v1.11.bin`;
2. packs them with `rkdeveloptool pack`;
3. sets the packed file's build time to the reference build's and
   recomputes its checksum, so the output is byte for byte reproducible;
4. writes the file and a `.sha256` beside it only if its sha256 is

       69fd1c0954705d65c9586596ea8d42624c5efb810757c924557773b036577fe2

   which is the loader used for every Maskrom backup and restore since
   2026-12-02, including a real recovery of a broken root partition.

It prints `OK` on success. Anything else prints `MISMATCH` and exits 1:
don't use that file.
