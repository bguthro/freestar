# Other Seestar models: S30, S30 Pro and S50 Pro

Freestar runs on the S50, and only on the S50. This page says what it would take to run on the S30, S30 Pro and S50 Pro. It is a
plan, not a promise: **nothing here has been tried on any of those scopes.** The project has one S50, and every claim of "works" in
this repository is about that unit.

## Where each claim comes from

| Mark | Meaning |
|---|---|
| **READ** | read in ZWO's published update packages and scripts (names, tables and structure only; clean room, see [the design](superpowers/specs/2026-11-13-freestar-design.md)). Cited in the driver specs and validation notes. |
| **OWNER** | a statement the project owner made, consistent with the packages. |
| **RECALLED** | from general knowledge of the public product pages. Not checked here. Verify before relying on it. |
| **UNKNOWN** | nobody has looked. |

## What the packages tell us

| | S50 (done) | S30 | S30 Pro | S50 Pro |
|---|---|---|---|---|
| SoC and userland | RV1126, 32-bit armhf, Linux 4.19.111 (**OBSERVED**) | RV1126, 32-bit armhf (**READ**) | 64-bit aarch64, Linux 6.1 (**OWNER**, **READ**: `iscope_64`) | 64-bit aarch64, Linux 6.1 (**OWNER**, **READ**) |
| Sensor | IMX462 (**OBSERVED**) | IMX662, plus a GC2083 (**READ**) | IMX585-class (**READ**: the 64-bit and the older 32-bit `S30P`/`S50P` folders carry imx585/imx586) | the same family; one 64-bit binary serves both Pro models (**READ**) |
| Capture path | raw frames from `rkcif`, no ISP, no `librkaiq` | full ISP and `librkaiq` (**READ**) | full ISP (**READ**) | full ISP (**READ**) |
| Cameras | one | two: a second, wide camera served by a second imager process on ports 4804 and 4702 (**READ**, `docs/validation/imager-anatomy.md`) | UNKNOWN (the 32-bit `S30P` is a two-camera model, **READ**) | UNKNOWN (the 32-bit `S50P` is a two-camera model, **READ**) |
| Focus motor | ZWO `eaf` stepper, 0 to 2600 (**OBSERVED**) | the `eaf` driver has an S30 variant (**READ**) | `dw9800` appears in the older Pro folders (**READ**) | the same |
| On-device AI | light | medium (**READ**) | heavy: a large `rknn2` model set (**READ**) | heavy (**READ**) |
| How ZWO updates it | dpkg packages and `.ko` swaps; no `updateEngine` | `updateEngine` full-image OTA with a recovery partition (**READ**) | the same (**READ**) | the same (**READ**) |
| Recovery lifeline | USB-C maskrom, **proven** | expected to be the same RV1126 behaviour, **UNKNOWN** | **UNKNOWN**, and the exact SoC is unresolved | **UNKNOWN** |
| Optics and sensor size | 250 mm, 2.9 um pixels, 1920 x 1080 (**OBSERVED**) | different; about a 1080p sensor (**RECALLED**) | different; about a 4K sensor (**RECALLED**) | **RECALLED** only if at all |

The S30 is the nearest relative: the same SoC and word size, a newer sensor, and a full ISP. The two Pro models are a different
platform: a 64-bit kernel and userland, and a heavier reliance on ZWO's trained models.

## What already carries over

Most of Freestar is plain Rust that talks to a few narrow interfaces, so it moves with a small number of seams:

- **The phone-app protocol.** The front (handshake, `rpc1` encryption, routing), the system daemon, discovery, the file server and the
  image filer speak the wire protocol and know nothing about the sensor. They need a build for the new architecture and a check that
  the model's firmware speaks the same protocol version. They are the cheapest part.
- **The solver, the stack and the plan logic.** Plate solving, registration, stacking, the goto loop and view plans work on frames, not on
  a sensor. They carry over once the frame size and optics are inputs and not constants.
- **The update, signing and rollback tooling** (`os/update/`) is generic, but the S50's rollback depends on the `p3i` kernel and the
  partition map, which are S50-specific (below).

## What is S50-specific

Each item is a place the code or the build names the S50. These are the real work.

1. **Recovery and boot chain.** The brick-safe model rests on the USB-C maskrom lifeline, proven only on the S50's RV1126, and on the S50's
   partition map (no spare root slot, no `updateEngine`). Each other model needs its own map and its own proof of recovery *before*
   anything is flashed. The S30 and Pro models have a recovery partition and `updateEngine`, so the safe mechanism is different, and
   probably easier to use, but it has not been mapped.
2. **The kernel.** Freestar's kernel is the 4.19.111 BSP with the S50's device tree and config. The Pro models run Linux 6.1 on aarch64:
   a different kernel, a different device tree, and the open drivers in `drivers/zwo/` (written against 4.19) would need porting. The S30 is
   on the S50's SoC and probably its kernel generation, so its device tree and a handful of drivers are the work.
3. **The sensor and capture drivers.** `drivers/zwo/imx462` and `video_rkcif` are for the IMX462 over sub-LVDS. The S30 needs an open
   `imx662` driver, and a Pro model needs one for the `imx585` family, each written the way the IMX462 one was: study the stock behaviour,
   write a spec, write the driver from the spec and public datasheets.
4. **The capture pipeline.** The S50 takes raw frames and runs its own processing, and so never needs ZWO's closed ISP tuning library
   (`librkaiq`). The S30 and Pro models are built around that ISP. Either the raw path exists on them too (to be checked on the
   hardware), or Freestar has to reimplement what the ISP does. The design calls this the hardest openness problem and says to defer it.
5. **Constants in the camera and imaging code.** The sensor size (1920 x 1080), the black-level and gain tables, the focal length and pixel
   size written into FITS headers, the focuser range (0 to 2600), and the hardware encoder setup (1080 x 1920) are S50 values. They
   should become a per-model profile read at start-up. Whether the solver tiles suit a different field of view is unchecked.
6. **A second camera.** On the two-camera models the stock imager runs a second process for the wide camera. Freestar has no wide camera
   support. The imager notes already recommend a model row in a device table, not code, for this.
7. **Build targets.** `os/build.sh` cross-builds for `armv7-unknown-linux-gnueabihf` only. The Pro models need an `aarch64` target. The NEON
   colour stage is written for `__ARM_NEON`, which aarch64 defines, so it may build there unchanged; that has not been tried.
8. **The AI features.** Denoise, star removal, sky segmentation and object detection run on the NPU with ZWO's models on the Pro models.
   Matching them is a machine-learning project of its own. The S50 does not need it, which is part of why it was the first target.

## A sensible order

1. **Get a unit and keep it safe.** Back it up the way [the S50 guide](guides/backup.md) does, and find its recovery path (UART, maskrom
   or recovery partition) *before writing anything*. Record the partition map and the boot chain.
2. **Boot Freestar's userland beside the stock system, with no drivers of ours.** The same "boots beside stock, relays to stock" idea as
   the S50: the front on 4700 relaying to the stock imager. This needs only the aarch64 or armhf build, the model's partition map, and a
   kernel that boots. It already gives a Freestar front, system and discovery on that model, without touching the camera.
3. **One daemon at a time takes over**, in the S50's order: the focuser and mount first (small, well-specified), then capture, then the
   stack and the live view. Each step is proved on the unit before the next.
4. **The sensor driver and the capture path** (items 3 and 4 above) come last on the S30 and are the gate on the Pro models.

On the S30, steps 1 to 3 look realistic for someone with a unit and the S50 notes to follow. On the Pro models, step 2 alone is a kernel
port, and the full camera path may not be possible without reimplementing the ISP.

## What would help

- **A person with an S30, S30 Pro or S50 Pro**, willing to take a backup, open the case for a serial console, and run read-only probes
  from this repository's tools. Without hardware, nothing past the lists above can be settled.
- **Corrections to this page.** The RECALLED and UNKNOWN entries are the weakest. If you know a model's real sensor, camera count, SoC or
  recovery behaviour, open an issue with how you know it (a photo of the board, a boot log, an `/etc/version`, a partition table).
- **Do not use these steps to flash anything yet.** The S50 recovery proof does not transfer, and a wrong write to a Pro unit could brick
  it with no known way back.

See also: [the design's model matrix](superpowers/specs/2026-11-13-freestar-design.md) (section 3.7), [the driver specs](specs/drivers/) and
[`docs/validation/imager-anatomy.md`](validation/imager-anatomy.md).
