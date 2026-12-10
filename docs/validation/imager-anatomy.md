# Anatomy of the stock imager

Static analysis of `zwoair_imager`, firmware v3.5.0 armhf, sha256 beginning `00134ab9fc29296b` (matches the unit's, see
`imager-survey.md`). Method this pass: `file`, `ldd`, and `strings` counts only. No disassembly yet, so every subsystem boundary
below is INFERRED from names and counts, not READ from a function.

## Question

What is the imager built from, what open-source parts does it contain, and what are its subsystems? Answers the sizing question for the
imager replacement and tells the reuse research (`docs/research/imager-reuse.md`) where to look.

## Build and linkage

READ (`file`, strings): a 32-bit ARM ELF executable, C++ built with GCC 8.3 (Linaro and Raspbian toolchain strings), dynamically linked
against the library list in `imager-survey.md` (OpenCV 3.2, cfitsio, WCSLIB, libnova, GSL, ffmpeg, libyuv, libcurl, OpenSSL 1.1, SQLite,
ONNX Runtime 1.14.1, Rockchip MPP, RKAIQ, RKNN) and four ZWO libraries (`libstar_detection`, `libstar_match`, `libzhistogram`,
`libsensor_tilt`). About 55,600 printable strings.

## Embedded components

READ for the dynamic ones (library names above). INFERRED: plate solving uses **astrometry.net**, run as a separate process: the imager
carries a shell fragment that looks for a running `astrometry-engine` and restarts it, and about 96 strings mention solving. astrometry.net
is BSD-licensed. Image I/O is cfitsio (FITS), libjpeg, OpenCV codecs and ffmpeg (video). Coordinates and ephemerides are libnova and WCSLIB.
Statistics are GSL. Machine-learning inference (ONNX Runtime and the Rockchip NPU API, 126 strings) is used by something that is not yet
named; candidates are star detection and focus. No GPL text was found in the strings (OpenCV, cfitsio, GSL and libnova are separate shared
libraries with their own licences; GSL and libnova are GPL, which matters for ZWO, not for us). The reuse document decides what Freestar may use.

## Subsystems

INFERRED from string-name counts (names, not behaviour): stacking (about 1,050 strings, the largest), comets and planets (about 420),
RTSP/RTMP streaming (about 320), dark and flat calibration (about 310), filter wheel and EAF focuser (about 190), mosaic (about 150),
ONNX/RKNN (about 125), plate solving (about 95), polar alignment (about 75), autofocus (about 40). The string "schedule" appears once,
so the scheduler (plan-scheduling in the spec) may be mostly table-driven or live elsewhere. Counts are weak evidence; Task 3 (request
surface) and a disassembly pass should confirm each.

## Threads and queues

Not examined. Needs the REA decompilation pass or an on-unit thread listing (`/proc/<pid>/task/*/comm`, read-only).

## Files and devices it opens

READ (path strings, not yet confirmed to be opened at start-up). Devices: `/dev/media%d`, `/dev/media2`, `/dev/iio:device%d` (the
magnetometer and IMU), `/dev/i2c-0`, `/dev/eaf-misc` (focuser), `/dev/pwm-gpio-misc`, `/dev/pwrled-misc`, `/dev/input/event0`, `/dev/rga`
(Rockchip 2D engine), `/dev/dri/card0`, random sources. Files: `/boot/Image/` (album root, with `AF/`, `DarkLibrary/`, `tmp_stitch/`,
`solve_fail_img/`, `photometry.json`), `/boot/zwoair_license`, `/boot/ASIAIR_Config.txt`. Contents of the licence and settings files were not
read (private).

## Ports and protocols it serves

OBSERVED on the unit: 4700 (JSON control), 4701, 4800 (events). The RTSP/RTMP strings point at the live streams on 4554 and 4555 in the spec
(`media/video.md`), which were not listening in the observed idle state. 4801 is Freestar's image filer already.

## Evidence

READ: strings and `file` on the firmware v3.5.0 binary. OBSERVED: `imager-survey.md`. Unreviewed: any decompilation.

## Still unknown

Whether `astrometry-engine` ships on the unit or is a bundled binary, and its version and index files. What the ONNX/RKNN models are for.
The thread structure and queues. Whether a function-level split into subsystems matches the string counts. Which ZWO library does which job
inside star detection and matching (their behaviour can be specified from inputs and outputs). The RTSP code's origin (live555, ffmpeg, own).
