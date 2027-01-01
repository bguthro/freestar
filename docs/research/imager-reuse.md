# Imager replacement: what can be reused

Every license statement below is INFERRED from the projects' public license terms as I know them (not re-fetched this pass, no
network research was done): verify the exact license and version before depending on any of it. Nothing here comes from ZWO's binary
beyond the library names in `imager-survey.md`.

## Question

For each subsystem of the stock imager (`imager-anatomy.md`), is there an open-source implementation Freestar can use or follow, and
under what license, so the replacement is written from published behavior and not from ZWO's code?

## License rules for this project

Freestar's daemons are GPL-3.0-or-later Rust. Allowed: permissive (MIT, BSD, Apache-2.0, Zlib) and LGPL libraries used as separate
shared libraries or by Rust bindings; GPL-3-compatible code. Not allowed without a separate decision: GPL-2-only code, anything with
a non-commercial or no-redistribution clause. When reuse is not possible, implement from the published algorithm. The stock imager's own
ZWO libraries (`libstar_detection`, `libstar_match`, `libzhistogram`, `libsensor_tilt`) are never reused, only specified by behavior.
The target is armv7 Linux with 512 MB-class memory, so pure Rust or small C libraries beat large frameworks.

## Outside projects checked (2026-12-10)

- **sidneycadot/ZWO-ASI-ReverseEngineering** (public domain, inactive). A 2015 study of the USB protocol of one ZWO desktop camera
  (ASI120MM-S, Aptina MT9M034 sensor) and its `libASICamera2` SDK; it also commits ZWO's SDK binaries. **Not usable**: the S50's camera is
  an IMX462 on the RV1126's own LVDS/ISP path, with no USB camera and no `libASICamera2`. Nothing in it applies, and we must not take the
  ZWO binaries it carries.
- **mconsidine/diofinder** (GPL-3.0, same license as Freestar, active). A Raspberry Pi plate-solving finder: camera process, solver
  process, Flask web UI, LX200 output, three-point polar alignment, dark/hot-pixel handling, OTA. Useful parts, in order:
  1. **Plate solver.** Its solver stack is Rust: `mconsidine/olive-solve` (Apache-2.0; a Rust port of cedar-solve/tetra3; the `tetra3`
     crate is plain Rust, the Python binding is a separate crate) and `mconsidine/sycamore-extract` (Apache-2.0 star extractor; pyo3 is
     not optional in its `Cargo.toml`, so using it from Rust needs a small feature-gate patch). This is a credible alternative to packaging
     astrometry.net for stage 2: in-process, a hint-seeded solve takes about 10 ms, no index-file daemon. **Open risk:** diofinder solves
     a 13.5 degree field; the S50 field is about 1.3 by 0.7 degrees, which needs a much deeper star database (Gaia-derived, CC BY-SA 3.0
     IGO, attribution required). A test on a saved S50 frame with a narrow-field database is the deciding experiment; the mount
     position as the attitude hint should help.
  2. **Polar alignment geometry** (`polar.py`, about 200 lines): fit the RA axis through three solves, then split the error into azimuth and
     altitude for a given latitude. Same method the stock three-point routine uses; read it as a check on our own implementation.
  3. **Patterns:** a lock-free triple-buffer frame slot between camera and solver, a dark-frame fast path (skip frames with peak under 20
     ADU), a solver-hang watchdog, FOV self-calibration. Ideas only; the camera side (picamera2/libcamera) does not apply to the RV1126.
  **Narrow-field test, 2026-12-10 (passed, with a database-size caveat).** Two S50 stacks (Trifid Nebula, 290 and 300 x 10 s, 1080 x 1920,
  2.37 arcsec/pixel, field 0.71 x 1.26 degrees) solved against their own plate-solved WCS. Database: Gaia DR3 stars brighter than G 12
  within 10 degrees of the target (40,961 stars, about 130 per square degree), built with cedar-solve's generator for fields 0.6 to 1.4
  degrees: 2.7 million patterns, 45 MB, 10 minutes on the Mac. Extraction (cedar-solve, sigma 3) found 127 and 106 stars; the brightest 60
  went to the solver. Results, identical in cedar-solve (Python) and olive-solve's Rust `tetra3` crate:

  | frame | matches | error vs WCS | Rust warm solve, Mac | Rust warm solve, on the S50 (armv7, 4 cores) |
  |---|---|---|---|---|
  | IRCUT stack | 38 | 1.9 arcsec | 3.7 ms | 23 ms |
  | LP stack | 39 | 0.5 arcsec | 3.7 ms | 21 ms |

  Loading the 45 MB database takes about 5 s on the unit (once per process). The field estimate is the **width** (0.71 degrees for the portrait
  frame), not the long side. Caveats: these are deep stacks in a dense Milky Way field, not single 2 to 10 s live frames at high latitude;
  and the database covers one 10-degree region. At this density a whole-sky database scales to about 6 GB, too big for the unit, so the
  workable design is a hint-seeded solve: the mount position picks a regional database (or tile) and `attitude_hint` narrows the search, with
  astrometry.net kept as the blind fallback (a whole-sky tetra3 database was tried and ruled out 2026-12-11: with no hint it solved 1 of 31 saved frames and needed about 800 MB of RAM). Next tests: single sub-frames, a sparse high-latitude field, and a tiled database size budget.
  The cargo build needed `generator` pinned to 0.8.5 for Rust 1.94.1 (kiddo pulls a newer one).
  Not wanted: its Python runtime (Freestar daemons are Rust), its LX200 server (the app speaks the Seestar protocol).
- Both projects are young (olive-solve and sycamore have no outside users yet); pin by commit and run their tests in our build.

## Plate solving

From strings in the stock imager binary (names and command-line text only, 2026-12-11): it runs `/usr/bin/solve-field` as a separate
command with `--use-sextractor --objs 100 --uniformize 0` and no tweak outputs, a position hint of `-3 ra -4 dec -5 180` (a 180 degree
radius, so effectively blind in position) and a pixel-scale band `-H -L` computed from focal length, pixel size and binning. After a
solve it compares the result with the mount target against a threshold tied to the field of view, and when they disagree too much it
clears the stack and takes the mount position as the target. Failed solves are kept in `/boot/Image/solve_fail_img/`. Its index files
are on the stock root file system, not in the unpacked package, so their size is unmeasured; the series 4100 scales 7-10 that suit the
S50 field total about 335 MB.

The stock imager appears to run **astrometry.net** (BSD-3-Clause) as a separate `astrometry-engine` process. Reusing the same engine,
packaged for the Freestar image with index files, is the cheapest path and keeps solves compatible. Alternatives: ASTAP (also an
open solver; check its license and Pascal build), or a Rust implementation of a quad-hash solver from the published method. The star
finder is separate: SEP (Source Extractor as a library, LGPL-3 or BSD) or a small Rust detector.

## Stacking and calibration

Open references: Siril (GPL-3, stacking, registration, calibration), DeepSkyStacker (GPL-3, C++), and the published algorithms (star
registration by affine fit, sigma-clipped mean, dark and flat subtraction). Siril's code is GPL-3 and compatible, but it is large;
following its algorithms in Rust is the likely route. OpenCV (Apache-2.0 from 4.5, BSD-3 before) covers warping and matching if a C++
library is acceptable; cross-building it for armv7 is heavy.

## Image formats and EXIF

FITS: cfitsio (a permissive NASA license) via a Rust binding, or a pure-Rust FITS crate. JPEG and PNG: `image`, `jpeg-encoder` (already
in the image filer's tree) and the standard codecs. EXIF: the stock `exiv2` helper is GPL-2+; Freestar can write EXIF itself with a Rust
crate. The image filer already produces ZWO-shaped JPEGs.

## Autofocus

Published method: sweep the focuser, measure star HFD or FWHM per position, fit a V-curve or parabola, move to the minimum (as in
KStars/Ekos, GPL-2+, and PHD2's focus helpers, BSD-3 per `phd2-reuse.md`). Implement from the method; the focuser driver (`eaf`) is
already open.

## Polar alignment

Published: three-point polar alignment as in PHD2's static and drift alignment and SharpCap's method, plus the stock app's workflow
(spec chapter `control/polar-alignment.md`). Needs the solver and mount motion. Implement from the geometry; no code reuse needed.

## Streaming and recording

RTSP/RTMP and AVI/MP4: ffmpeg or GStreamer (LGPL, GPL parts excluded) or live555 (LGPL). The hardware encoder is Rockchip MPP
(vendor, binary libraries), which has no open replacement on this SoC. Software encoding is the open fallback at lower frame rates.

## Scheduler and mosaic

Table-driven plan execution over the guider and camera: no third-party code needed. Mosaic tiling is geometry on top of goto and
solve.

## Verdicts

| subsystem | candidate | license | verdict | notes |
|---|---|---|---|---|
| plate solving | astrometry.net engine, or olive-solve (tetra3, Rust) | GPL-3.0-or-later as distributed (own code BSD-3, links GPL libraries incl. GSL); olive-solve Apache-2.0 | reuse | astrometry.net is what the stock imager runs; olive-solve needs the narrow-field test (below) |
| star detection | SEP, or sycamore-extract (Rust) | SEP mixed per file: LGPL-3.0 (SExtractor-derived), BSD-3, MIT; sycamore Apache-2.0 | reuse | replaces `libstar_detection` by behavior |
| star matching | published quad/triangle matching | n/a | implement | replaces `libstar_match` by behavior |
| stacking | Siril / DSS algorithms | Siril GPL-3.0; DeepSkyStacker BSD-3-Clause | implement from method, optional reuse | large; staged after capture works |
| FITS and JPEG | cfitsio binding, `image` crate | cfitsio NASA permissive license; `image` MIT/Apache-2.0 | reuse | |
| EXIF | `kamadak-exif` (Rust) | BSD-2-Clause | reuse | Exiv2 is GPL-2.0-or-later, so license-compatible, but a C++ dependency we do not need |
| autofocus | KStars/PHD2 methods | KStars mostly GPL-2.0-or-later (mixed); PHD2 BSD-3-Clause | implement | focuser driver already open |
| polar alignment | published geometry | n/a | implement | needs solver and mount |
| streaming | ffmpeg or live555; Rockchip MPP for hardware encode | FFmpeg LGPL-2.1-or-later (GPL only with `--enable-gpl`); live555 LGPL-3.0 (from memory, not re-checked); MPP Apache-2.0 and MIT | reuse as library | MPP is open source, not a vendor binary; the kernel side is the BSP's `mpp_service` driver |
| ISP and 3A | Rockchip RKAIQ (`camera_engine_rkaiq`) | Apache-2.0 framework; AE, AWB and AF ship as prebuilt libraries only | reuse the framework, manual exposure and gain | public copies exist (Rockchip toybrick, Khadas); astro capture runs manual exposure, so the prebuilt AE/AWB/AF may be avoidable; needs its own survey |

## Evidence

INFERRED from public license terms known to the author, no fetch this pass. READ: library names from `imager-survey.md`.

## Still unknown

Versions to pin (licenses verified 2026-12-10 from each project's own license files; live555 not re-checked); whether astrometry.net's engine is present on the unit and how big its index set is; armv7
build cost for Siril-grade stacking; whether the open `rkisp` replacement exists in mainline for the RV1126; the Rockchip MPP encoder's
license terms for redistribution.
