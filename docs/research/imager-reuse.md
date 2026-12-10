# Imager replacement: what can be reused

Every licence statement below is INFERRED from the projects' public licence terms as I know them (not re-fetched this pass, no
network research was done): verify the exact licence and version before depending on any of it. Nothing here comes from ZWO's binary
beyond the library names in `imager-survey.md`.

## Question

For each subsystem of the stock imager (`imager-anatomy.md`), is there an open-source implementation Freestar can use or follow, and
under what licence, so the replacement is written from published behaviour and not from ZWO's code?

## Licence rules for this project

Freestar's daemons are GPL-3.0-or-later Rust. Allowed: permissive (MIT, BSD, Apache-2.0, Zlib) and LGPL libraries used as separate
shared libraries or by Rust bindings; GPL-3-compatible code. Not allowed without a separate decision: GPL-2-only code, anything with
a non-commercial or no-redistribution clause. When reuse is not possible, implement from the published algorithm. The stock imager's own
ZWO libraries (`libstar_detection`, `libstar_match`, `libzhistogram`, `libsensor_tilt`) are never reused, only specified by behaviour.
The target is armv7 Linux with 512 MB-class memory, so pure Rust or small C libraries beat large frameworks.

## Plate solving

The stock imager appears to run **astrometry.net** (BSD-3-Clause) as a separate `astrometry-engine` process. Reusing the same engine,
packaged for the Freestar image with index files, is the cheapest path and keeps solves compatible. Alternatives: ASTAP (also an
open solver; check its licence and Pascal build), or a Rust implementation of a quad-hash solver from the published method. The star
finder is separate: SEP (Source Extractor as a library, LGPL-3 or BSD) or a small Rust detector.

## Stacking and calibration

Open references: Siril (GPL-3, stacking, registration, calibration), DeepSkyStacker (GPL-3, C++), and the published algorithms (star
registration by affine fit, sigma-clipped mean, dark and flat subtraction). Siril's code is GPL-3 and compatible, but it is large;
following its algorithms in Rust is the likely route. OpenCV (Apache-2.0 from 4.5, BSD-3 before) covers warping and matching if a C++
library is acceptable; cross-building it for armv7 is heavy.

## Image formats and EXIF

FITS: cfitsio (a permissive NASA licence) via a Rust binding, or a pure-Rust FITS crate. JPEG and PNG: `image`, `jpeg-encoder` (already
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

| subsystem | candidate | licence | verdict | notes |
|---|---|---|---|---|
| plate solving | astrometry.net engine | BSD-3 | reuse, package for armv7 | already what the stock imager appears to run; needs index files |
| star detection | SEP or a Rust detector | LGPL-3 / BSD, or own | reuse or implement | replaces `libstar_detection` by behaviour |
| star matching | published quad/triangle matching | n/a | implement | replaces `libstar_match` by behaviour |
| stacking | Siril / DSS algorithms | GPL-3 | implement from method, optional reuse | large; staged after capture works |
| FITS and JPEG | cfitsio binding, `image` crates | permissive | reuse | |
| EXIF | Rust crate | permissive | reuse | `exiv2` is GPL-2+, do not ship |
| autofocus | KStars/PHD2 methods | GPL-2+ / BSD-3 | implement | focuser driver already open |
| polar alignment | published geometry | n/a | implement | needs solver and mount |
| streaming | ffmpeg or live555 | LGPL | reuse as library | hardware encode is Rockchip MPP, vendor binary |
| ISP and 3A | Rockchip RKAIQ | vendor | unknown | no open path found; needs its own survey |

## Evidence

INFERRED from public licence terms known to the author, no fetch this pass. READ: library names from `imager-survey.md`.

## Still unknown

Exact licences and versions (verify each); whether astrometry.net's engine is present on the unit and how big its index set is; armv7
build cost for Siril-grade stacking; whether the open `rkisp` replacement exists in mainline for the RV1126; the Rockchip MPP encoder's
licence terms for redistribution.
