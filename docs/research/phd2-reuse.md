# PHD2: may we reuse its code, and how the guider methods map onto it

Plan 1, Task 5. The stock guider is built from PHD2 (Open PHD Guiding; its `.cpp` names appear in the guider's error
strings, e.g. `camera.cpp:417`). This document answers the licence question for `freestar-guider` and maps each v1
guiding method to the PHD2 component it corresponds to. Upstream: https://github.com/OpenPHDGuiding/phd2.

## Licence (checked 2026-12-08)

READ from upstream `master` on 2026-12-08:

- `LICENSE.txt` at the repository root is a **3-clause BSD licence** ("Redistribution and use in source and binary
  forms ... 1. retain the copyright notice, this list of conditions and the disclaimer; 2. reproduce them in
  documentation for binary distributions; 3. the names of the copyright holder and contributors may not be used to
  endorse or promote derived products without permission"). Copyright lines: "(c) 2013-2019, Open PHD Guiding development
  team" and "(c) 2014-2015, Max Planck Society".
- Individual source files carry their own headers. `src/guide_algorithm_hysteresis.cpp` says "This source code is
  distributed under the following "BSD" license" with the same three clauses, credits Bret McKee (2012) and Craig Stark
  (2006-2010) and names them in clause 3. `src/guide_algorithm_gaussian_process.cpp` carries "@copyright Max Planck
  Society" with named authors and no licence text of its own.
- The README does not mention a licence.
- Note: the files differ in which names clause 3 protects; any file we copy from keeps its own header.

## Verdict

**Reuse allowed with notices.** BSD-3-Clause code may be copied or ported into a crate licensed `GPL-3.0-or-later` (all
five Freestar crates are): BSD-3-Clause is GPL-compatible. Conditions: keep each file's copyright notice, licence text
and disclaimer for anything copied or closely ported (a `THIRD_PARTY` or per-file notice, and a notice in the
distribution beside the binary), and never use the names of PHD2's authors or the Max Planck Society to promote
Freestar. Ideas, algorithms and parameter names are not copyrightable; only expression is.

This does not change the design's choice: a **Rust reimplementation of the behaviour**, not a port, because the
spec fixes the wire behaviour and parameters (below) and the guider has no real camera to drive (see
`docs/validation/guider-frame-source.md`). Where plan 3 ports a numeric routine line-for-line, it carries the notice.

## Method to PHD2 map

PHD2 component names are from the upstream `src/` listing (READ, 2026-12-08): `guider.cpp`, `guide_algorithm*.cpp`,
`calibration_assistant.cpp`, `guiding_stats.cpp`, `guidinglog.cpp`, `camera.cpp`, `phd.cpp`. The method rows are from
`daemons/guider/spec/guider/guiding.md`; the component mapping is INFERRED from names, not read from the guider's code.

| Method | Corresponds to in PHD2 | Notes |
|---|---|---|
| `set_connected` / `get_connected` / `set_all_connected` | `Guider`/`PhdController` connect of camera and mount | the imager's `CheckGuiderConnect` needs `"mount_name"` in the reply |
| `loop` | `Guider` looping exposures (`LoopingExposures` events) | frames come from the simulator in the stock guider |
| `find_star` | `Star::AutoFind` via `Guider::AutoSelect` | fails 316 with no frame; refused while calibrating |
| `guide` | `Guider::StartGuiding` after calibration | `settle` object required; reply 0 means accepted |
| `dither` | `Guider::Dither` | refused unless guiding; amplitude in pixels times a stored scale |
| `stop_capture` | `PhdController`/`Guider::StopCapturing` | always reply 0 |
| `flip_calibration` / `get_flip_calibration` | `Mount::FlipCalibration` | the stock 32-bit guider has no `flip_calibration` string (see the gaps document) |
| `speed_move_ratio` | not PHD2; ZWO's | stores per-camera pixel scale |
| settle logic (`SettleBegin`, `Settling`, `SettleDone`) | PHD2's settle (`GuidingStats`, settle params) | pixels, time, timeout |

## Parameters and defaults fixed by the spec

READ (spec `guiding.md` R28 to R34a): `guide.settle` = `{pixels, time, timeout}`, all required; `pixels` is arcseconds
converted with the camera's arcsec per pixel; `time` and `timeout` whole seconds. `dither` takes `amount` (pixels,
sign ignored). Algorithm parameters per axis: Hysteresis `hysteresis` (0 to 1), `aggression` (above 0, up to 2),
`minMove` (at least 0); Lowpass `slopeWeight`, `minMove`; Lowpass2 `aggressiveness`, `minMove`; Resist-switch
`aggression` (above 0, up to 1), `fastSwitch`, `minMove` (above 0). Out-of-range values answer 322 and persist the
substitute in the R34a table (for example Hysteresis `aggression` 0.1 below range, 2.0 above; Lowpass `minMove` 0.2).
Defaults of the algorithms themselves are not stated by the spec: **to be read from the stock guider** in plan 2.

## Evidence

- READ: upstream `LICENSE.txt`, `src/guide_algorithm_hysteresis.cpp` header and `src/guide_algorithm_gaussian_process.cpp`
  header (fetched 2026-12-08), the upstream root and `src/` file listings, the README; spec `guiding.md` R26 to R34a.
- INFERRED: the method-to-component mapping.

## Still unknown

- Which PHD2 version the guider was built from, and so which upstream files match it (their git history differs).
- Whether ZWO modified the PHD2 files they ship (their notices may differ).
- The defaults of the guide algorithms in the stock guider.
- Whether the licence of every file in `src/` is BSD (only two headers were read).
