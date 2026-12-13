# Charger temperature implementation plan

> For agentic workers: use superpowers:executing-plans. Steps use checkboxes.

**Goal:** the kernel's bq25890 driver exposes `temp` (whole degrees C) so stock reports the real battery and charger state.

**Spec:** [`../specs/2026-12-13-charger-temp-design.md`](../specs/2026-12-13-charger-temp-design.md)

## Global constraints

- Kernel patches live in `tools/kernel/patches/` and are applied by `tools/kernel/prepare-source.sh`; build with the gcc6 image (`tools/kernel/README.md`).
- Release kernel is `out/p3i/zImage`, built with the embedded initramfs (`os/README.md`, step 3); keep the previous one before replacing it.
- A kernel release is installed one at a time, with rollback; the scope must be on external power (the owner's charger) and charged before a reboot test.
- No stock code or capture is committed; the constants come from the TI public datasheet and the observed unit.

## Task 1: the conversion, tested on the host

- [ ] Write `tools/tests/test_kernel_bq25890_temp.py`: extract `bq25890_temp.h` from patch `0003`, compile it with `cc` against a tiny main, and check
  `bq25890_tspct_to_celsius(reg, &c)`: reg 0 returns -1; reg 112 gives 0; reg 60 gives 39; reg 30 gives 59; reg 127 gives -14; reg 25 gives 63; reg 77 gives 27.
  Also check the patch adds the property to the props array and the `-ENODATA` guards. Run it and watch it fail (no patch yet).
- [ ] Make the patch: edit the tree in the `seestar-kernel-src` volume, `git format-patch`, save as `0003-power-bq25890-expose-temp-from-tspct.patch`; run the test and watch it pass.
- [ ] Re-run `prepare-source.sh` and check the three patches apply cleanly from scratch.
- [ ] Commit.

## Task 2: build the kernel

- [ ] Build `out/p3i` with the gcc6 image and the current initramfs (keep the old as `out/p3i-before-0003`). The build must report release 4.19.111.
- [ ] Compare the new `zImage` with the old: same size within a few hundred bytes, `modules.builtin` identical.

## Task 3: release and prove on the unit

- [ ] Build the root image, package with `out/p3i/zImage` from a clean tree, verify, upload, wait for `CONFIRMED`.
- [ ] On the charged scope: `bq25890-charger/temp` exists and reads a sensible whole-degree value; `pi_get_info` reports the kernel's capacity, charge state and a
  matching `battery_temp`; `get_device_state` agrees.
- [ ] Record in `docs/validation/`, update STATUS and `deferred.md` (the battery row), commit.

## Review focus

- A trustworthy-looking but wrong hot reading (NTC open or shorted, ADC off) must not reach stock as 60 or above.
- The unit must still boot and update after the kernel change (rollback).
