# Imager replacement: staged roadmap and estimate

Written 2026-12-09 from Tasks 1, 2, 3, 5 and 6 of `docs/superpowers/plans/2026-12-09-imager-evidence-and-survey.md`. **Task 4 (camera path)
is not written yet**, so every camera and ISP figure below is the least certain in this document.

## Question

How much work is left until no ZWO code runs on the S50, in what order, and what should be planned next?

## Inputs

`imager-survey.md` (what is left, with sizes), `imager-anatomy.md` (what the imager contains), `imager-request-surface.md` (285 control
methods in groups), `imager-reuse.md` (open components, licences to verify), `imager-takeover-options.md` (front and relay with an nftables
redirect), and the guider daemon's experience as the unit of measure below.

## What is left

Userland: the imager (12.7 MB, about 285 control methods, 75 events, streaming, stacking, solving, alignment, focus, mosaic) with four ZWO
libraries; Bluetooth (`air_ble`, `bsa_server`); the supervisor, crash handler and helper scripts. Kernel and vendor: the ISP modules
(`video_rkisp`, `video_rkispp`) and Rockchip userland (MPP, RKAIQ, RKNN), `galcore`, `bcmdhd`. The camera sensor and capture drivers, the
focuser, beeper, magnetometer and LED drivers already have open versions. Five daemons are replaced.

## Stages

| stage | what it replaces | depends on | size | proof on the unit |
|---|---|---|---|---|
| 0 front | pass-through for 4700/4800 with its own admission check | nftables on the unit, takeover proof | small | relay `test_connection` and a getter; second client; rollback by deleting the rule. **4700: done 2026-12-10** (`freestar-front`, iptables-legacy redirect; `docs/validation/front-on-unit.md`); 4800 deferred |
| 1 system | network, power, time, location, settings, object lists, plans (about 100 methods, no hardware) | stage 0 | medium | app-visible parity checked method by method with the stock answers. **Done 2026-12-10, narrower than planned:** of 77 classified methods, 5 are answered by `freestar-system`, `set_setting` (`lang`, `beep_volume`) is written through, and 8 factory methods are refused. The rest stay with stock, because the stock imager holds or reads their state. Network, power and object lists move to later stages (`docs/validation/system-classification.md`, `docs/validation/system-on-unit.md`). |
| 2 solving | plate solving and annotation from stored frames; star detection and matching | stage 0 (astrometry.net on the unit dropped: olive-solve, a Rust tetra3, with regional Gaia tiles) | medium | solve stored frames; compare with stock results. **Done 2026-12-11:** `freestar-solve` solved 589 of astrometry.net's 594 solves of the 611 saved 10 s frames within 10″, with no false solve, in about 70 ms warm on the unit (`docs/validation/solver-on-unit.md`). Installed release 0.3.1-236 extracts at sigma 2 (99.2 % of the reference; 223 had sigma 3 at 70 %) and runs `freestar-solved` on loopback 4750. Annotation from OpenNGC. A command and a loopback daemon; blind solving deferred |
| 3 camera | capture from the open sensor and capture drivers; exposure and gain control; frame formats | stage 0, the camera path document, ISP decision | large, uncertain | dark frames indoors compared with stock |
| 4 imaging | live view, stacking, dark and flat calibration, recording, RTSP streams, the 4800 image socket | stages 2 and 3 | large | stacked frames and a stream under the stock app's expectations Planned in phases 4a to 4f: `docs/superpowers/plans/2026-12-11-imaging-stage4.md` (4a re-stacks the saved sub-frames and compares with stock's own stacks) |
| 5 control | focus and filter wheel, polar alignment, mosaic and scheduler | stages 2 to 4 | medium | on-sky only |
| 6 radio and kernel | Bluetooth stack and app, ISP/GPU/Wi-Fi vendor modules, supervisor and crash handler | independent of 1 to 5 | very large, unknown | per item |

## Estimates

One guider-equivalent (G) is the effort the guider daemon took, from plan to proven on the unit. Ranges, not points. This **assumes** the
takeover front works as in `imager-takeover-options.md` (unproven), the reuse verdicts hold after licence verification, the open sensor and
capture drivers meet the imager's needs without changes, and no stage needs a stock-boot analysis of a new binary beyond one capture.
Stage 0: 0.2 to 0.5 G. Stage 1: 0.5 to 1 G. Stage 2: 0.5 to 1.5 G. Stage 3: 1 to 3 G. Stage 4: 1.5 to 4 G. Stage 5: 1 to 2 G. Stages 0 to 5, the
imager itself: about 5 to 12 G. Stage 6 is a separate programme: the supervisor and scripts 0.2 to 0.5 G; Bluetooth 1 to 3 G; the vendor
ISP, GPU and Wi-Fi modules, which would need clean-room kernel drivers for undocumented hardware, 2 to 6 G or more, with no confidence that
all are feasible (the ISP and NPU depend on vendor firmware blobs). "All ZWO code replaced" is therefore on the order of 8 to 20+ G, the
imager being the first half.

## Risks and unknowns

The camera and ISP path (Task 4 is open; `strace` needs an owner-approved window); the camera stack hangs on runtime unload, so testing is
boot-time only; the app's tolerance of answers from a different implementation (shape fidelity); whether nftables is in the image; the
unverified licences; the vendor blobs (RKAIQ, MPP, RKNN) with no open replacement found; the method grouping, which is by name only and unchecked against the handlers; on-sky behaviour (stacking quality, alignment) only provable at night and with the owner.

## Recommended next plan

Two small steps, in this order: (1) finish Task 4 with the owner (camera path, one 60-second trace window), because it resolves the largest
uncertainty in the estimate; (2) a plan for stage 0, the front and relay, with its on-unit proof, because it is cheap, proves the whole
approach, and changes nothing the app can see.

## Evidence

Derived from the documents named under Inputs; estimates are INFERRED from the guider daemon's effort and have no external check. The
sizes in G will change as soon as Task 4 and the stage 0 proof are done.
