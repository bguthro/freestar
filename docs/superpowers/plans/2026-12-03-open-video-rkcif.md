# Open `video_rkcif` (ZWO revision) driver: implementation plan

> Plan written overnight under the owner's standing instruction; **not
> reviewed by the owner** before implementation. **Host build only.** A
> runtime reload of the camera stack took the unit offline on 2026-12-03
> (`docs/validation/kernel-source.md`); testing on the unit needs a boot-time
> load, and that is the owner's decision.

**Goal:** `drivers/zwo/video_rkcif/`, the public Firefly v2.2.5e
`drivers/media/platform/rockchip/cif/` sources (v00.01.0a) with the three
changes in `docs/specs/drivers/video_rkcif-zwo-delta.md` applied. It is built
by `tools/kernel/build-zwo-drivers.sh` into `out/zwo/video_rkcif.ko`, with the
same module name, parameters and `.modinfo` as stock.

**Spec:** `docs/specs/drivers/video_rkcif-zwo-delta.md`. Anything not listed
there stays as in the public source.

## Global constraints

- **Clean room (D4).** Never read `~/dev/firmware/**`,
  `~/Development/firmware/**`, any `drivers_decompiled` directory, or any ZWO
  `.ko`. Sources: the delta spec, this repo, and public kernel source (the
  Docker volume `seestar-kernel-src`, `/src/v2.2.5e`).
- **Base:** copy exactly the public files that `video_rkcif.ko` is built from
  (see that directory's `Makefile` and the kernel config in
  `tools/kernel/seestar-s50.config`) verbatim as the first commit, keeping the
  headers. Then apply each of the three changes in its own commit, citing the
  spec section. Use `struct rkmodule_sensor_offset` and the ioctl number from
  `drivers/zwo/include/zwo_rkmodule.h` (added by the `imx462` work); if that
  header doesn't exist, create it with exactly the spec's definition.
- **Build:** vermagic `4.19.111 SMP preempt mod_unload ARMv7 p2v8`; no new
  warnings beyond any the public source already gives (list them);
  byte-reproducible; the existing open-driver hashes unchanged. Check, by
  `modinfo`, that the module parameters are the stock four: `debug`,
  `debug_csi2`, `version`, `clr_unready_dev`.
- **No device access.**

## Task 1

1. **Sensor offset** (spec §1): in the active-crop computation, query the
   terminal sensor with the ZWO ioctl and add `left`/`top`. On failure, log
   "Err: get sensor offset config failed!!" and use 0.
2. **`S_SELECTION`** (spec §2):
   - forward to the terminal sensor on pad 0;
   - `-ENOIOCTLCMD`, or no `set_selection`, counts as success;
   - on success, store the result as the stream's sensor crop and as the
     terminal sensor's selection;
   - the extended debug log.
3. **Reset** (spec §3): no quick-stream path; stop and start every subdev with
   `s_stream`.

Host tests: only where a pure function can be extracted (for example, the
crop-plus-offset arithmetic in a small `rkcif_zwo_logic.h`). Don't refactor the
public driver to make it testable.

Done when:
- it builds and is reproducible;
- open-drivers.md has a `video_rkcif` section: provenance, the hash, a diff
  stat against the public base, Differences and rulings, and "not run on the
  unit";
- it is committed on main, unpushed.
