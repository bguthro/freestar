# freestar-imager, plan 1: survey, evidence and staging Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn "how much ZWO code is left" into a measured answer, and settle the unknowns the imager replacement depends on (what the imager is made of, how frames reach it, which requests it owns, what can be reused, and whether Freestar can take it over in stages), before any imager code is written.

**Architecture:** Documents under `docs/validation/` and `docs/research/`, each with an entry in a pytest "document check" (required headings and evidence labels) so a deliverable cannot be left half-written, the same pattern as `tools/tests/test_guider_evidence_docs.py`. The last task turns the evidence into a staged order of work and an effort estimate, and names the plans that follow.

**Tech Stack:** Python 3 + pytest (`tools/`, run with `cd tools && uv run pytest`), `strings`/`readelf`-style inspection, the REA MCP tools for static analysis of the stock binaries, read-only commands over `ssh pi@192.168.11.124`.

**Spec:** `docs/superpowers/specs/2026-11-13-freestar-design.md` (the project design; owner goal "Shrink the stock world", memory note `project-updater-daemon`). Protocol spec: `/Users/bguthro/dev/seestar-spec` (read its HEAD in Task 1 and cite it). Command evidence: `docs/research/command-usage.md`. No imager-specific design exists yet: this plan produces the evidence one will argue from. Ledger note: rulings made here are provisional until that design is approved.

**Plans that follow (written after Task 7, because their scope depends on these answers):** an imager design document, then the first stage plan the staging document recommends.

## Global Constraints

- Clean room: documents describe behaviour (bytes, texts, order, timing, formats), never ZWO code. No ZWO binary, script, capture file or library is committed. Open-source components found inside the imager are named with their licence, and implementing from their public behaviour is a separate, recorded decision (Task 5). Never suggest asking ZWO for source (memory `project-zwo-no-gpl-source`).
- Every claim carries a label: OBSERVED (seen on the unit, with date and boot), READ (static analysis, with binary name, firmware version and sha256 prefix), INFERRED, or unresolved. A READ claim names the function or address it came from. "Still unknown" lists what could not be shown.
- Binary under study: the unit's `zwoair_imager`, firmware v3.5.0 armhf, at `~/Development/firmware/unpacked/v3.5.0/iscope/deb/out/home/pi/ASIAIR/bin/` (sha256 begins `00134ab9fc29296b`; re-check it in Task 1 and stop if it differs from the unit's).
- The unit (192.168.11.124) is touched read-only: `ps`, `ss`, `lsmod`, `modinfo`, reading `/proc` and `/sys`, listing directories, `journalctl`. **No** module load or unload (memory `project-camera-stack-unload-hangs`), no write to `/dev/ttyS3`, no slew, no `set_*`/`scope_*` setter, no Seestar app (memory `project-app-forces-upgrade`), no reboot without the owner. `strace` or `ltrace` of the imager happens only in Task 4, only in a window the owner approves, short, with the scope indoors and parked, and its raw output stays in the session scratchpad.
- Secrets and private data (licence values, Wi-Fi credentials, the owner's location, serial numbers, file contents under the home directory) are never printed, saved or committed: record shapes and lengths only.
- Freestar daemons only ever run under a Freestar boot (memory `feedback-stock-means-no-freestar`): this plan needs no stock boot.
- Standing rules: commit and push straight to main; commit trailer exactly `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` then `Claude-Session: https://claude.ai/code/session_01VrJF2bf1Rxr9UmxmVEEKmF`; a command that depends on state is never handed over and then followed by a state change; never `pkill -f` a pattern that appears in its own command.

## Review Focus

- A static finding written up as fact: each needs its label, binary version and function or address, and "Still unknown" must list what could not be shown (Tasks 2 to 5).
- A survey that counts only processes: kernel modules (stock and open), shell scripts, and libraries loaded by the imager are ZWO code too, and must each be classed (Task 1).
- Private data in an observation: the imager opens licence and settings files; record paths and sizes only (Tasks 1, 4).
- A trace that disturbs the unit: `strace` slows the imager and its camera threads; stop at the first sign of dropped frames or a stalled socket, and never attach while the scope moves (Task 4).
- Estimating before the evidence is in: the estimate in Task 7 must cite the other documents and give ranges with their assumptions, not one number.
- Assuming the imager can be wrapped: whether the stock imager tolerates a different 4700 owner or port is unproven until Task 6 says so.

## Interfaces (documents later plans consume)

- `docs/validation/imager-survey.md` (Task 1): every ZWO-origin item still running or loaded, class, size, and its Freestar status.
- `docs/validation/imager-anatomy.md` (Task 2): linked libraries, embedded components with licences, subsystems, threads, files and devices it opens.
- `docs/validation/imager-request-surface.md` (Task 3): the 4700 method table by subsystem, with dependencies and usage.
- `docs/validation/imager-camera-path.md` (Task 4): the frame path from sensor to socket, formats, rates, and what the open drivers already provide.
- `docs/research/imager-reuse.md` (Task 5): per subsystem, the open-source components that can be reused and their licence verdicts.
- `docs/validation/imager-takeover-options.md` (Task 6): can the stock imager and a Freestar front coexist, and how.
- `docs/research/imager-roadmap.md` (Task 7): staged order, per-stage size, estimate ranges, open risks.

---

### Task 1: Survey of ZWO code still on the unit

**Files:**
- Create: `docs/validation/imager-survey.md`, `tools/tests/test_imager_evidence_docs.py`

**Interfaces:** Produces `tools/tests/test_imager_evidence_docs.py::REQUIRED: dict[str, list[str]]` mapping a document path (repo-relative) to the headings it must contain, and test `test_each_imager_document_has_its_headings_and_a_label` that checks every entry exists, has every heading, and contains at least one of `OBSERVED`, `READ`, `INFERRED`. Produces the survey table later tasks cite by row name.

- [ ] **Step 1: Write the failing test** with `REQUIRED` holding the survey document and the headings `## Question`, `## Method`, `## Running processes`, `## Listening ports`, `## Scripts and helpers`, `## Kernel modules`, `## Libraries`, `## Replaced so far`, `## Still ZWO`, `## Evidence`, `## Still unknown`, plus a check that `## Still ZWO` contains a markdown table whose header row has the columns `item | kind | size | needed by | notes`.
- [ ] **Step 2: Run it.** `cd tools && uv run pytest -q tests/test_imager_evidence_docs.py`. Expected: FAIL (document missing).
- [ ] **Step 3: Gather the facts** (read-only, under the current Freestar boot) and write the document. Record the date, boot and release (`freestar status`). Cover: `ps -eo pid,user,rss,comm,args`; `ss -ltnp` (the unidentified owners of every port; 4350 and 4361 are Freestar's updater); `/home/pi/ASIAIR/bin` and `lib` listings with sizes (`zwoair_imager`, `air_ble`, `bsa_server`, `crashpad_handler`, `exiv2`, `AM_Test`, `beeper`, `flash_power_led`, the shell scripts); `lsmod` with, for each module, `modinfo` license, `srcversion`, and whether it is a Freestar-built open module (compare against `docs/validation/open-drivers.md`) or the stock binary (`galcore`, `bcmdhd`, `video_rkispp`, `video_rkisp`, and any other); the imager's `NEEDED` libraries and the library directory contents. Classify each item: `replaced`, `open driver (in use)`, `stock, userland`, `stock, kernel`, `third-party open source (stock build)`, `Freestar stub`. Fill `## Still ZWO` as the table above, sorted by size of the thing replaced.
- [ ] **Step 4: Run the test.** Expected: PASS.
- [ ] **Step 5: Commit** `docs/validation/imager-survey.md tools/tests/test_imager_evidence_docs.py` as `docs(imager): survey of the ZWO code still on the unit`.

### Task 2: What the imager is made of (static)

**Files:**
- Create: `docs/validation/imager-anatomy.md`
- Modify: `tools/tests/test_imager_evidence_docs.py` (add the entry first)

**Interfaces:** Consumes `REQUIRED`. Produces the subsystem list (names and boundaries) Tasks 3 to 7 use.

- [ ] **Step 1: Add the entry** with headings `## Question`, `## Build and linkage`, `## Embedded components`, `## Subsystems`, `## Threads and queues`, `## Files and devices it opens`, `## Ports and protocols it serves`, `## Evidence`, `## Still unknown`.
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Establish the facts** with the REA tools (open the binary, `binary_overview`, strings, imports, named procedures; close it when done) and write the document. Questions, each answered or listed under "Still unknown": (a) language, compiler, static or dynamic linkage, and the libraries linked; (b) embedded third-party components identified by version strings and licence texts (image I/O, EXIF, FITS, solvers, linear algebra, JSON, RTSP/RTMP, anything GPL, LGPL or otherwise copyleft); (c) the subsystems, each named from evidence: camera capture, live view, stacking, plate solving, polar alignment, autofocus, scheduler, mosaic, file and album, settings, events, log; (d) threads and the queues between them; (e) which device nodes, files and sockets it opens at start-up; (f) which of 4700, 4701, 4800, 4554 and 4555 it serves.
- [ ] **Step 4: Run the test.** Expected: PASS.
- [ ] **Step 5: Commit** `docs/validation/imager-anatomy.md tools/tests/test_imager_evidence_docs.py` as `docs(imager): what the stock imager is made of`.

### Task 3: The request surface (catalog and observation)

**Files:**
- Create: `docs/validation/imager-request-surface.md`
- Modify: `tools/tests/test_imager_evidence_docs.py`

**Interfaces:** Consumes the subsystem names from Task 2 and `docs/research/command-usage.md`. Produces a table `method | subsystem | needs (camera, mount, solver, storage, none) | sender (app, imager, both, none)` that the roadmap sizes stages from.

- [ ] **Step 1: Add the entry** with headings `## Question`, `## Source and method`, `## By subsystem`, `## Dependencies between subsystems`, `## Events the imager emits`, `## Methods the imager sends to the guider`, `## Unused and risky methods`, `## Evidence`, `## Still unknown`; and a check that `## By subsystem` holds a table with the header columns above.
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Build the table** from the spec catalog (`/Users/bguthro/dev/seestar-spec/catalog/control` and `video`, with the revision stated), `docs/research/command-usage.md`, and the Freestar guider's journal traces of what the imager sends it (`journalctl -u freestar-guider`, method and code only, read-only). Record counts per subsystem and which methods the stock app and the imager actually use, and mark the 40 unused control methods. List events by name. Keep the guider-relay methods separate from the ones the imager answers itself.
- [ ] **Step 4: Run the test.** Expected: PASS.
- [ ] **Step 5: Commit** `docs/validation/imager-request-surface.md tools/tests/test_imager_evidence_docs.py` as `docs(imager): the 4700 request surface by subsystem`.

### Task 4: The camera data path (static, then a short trace)

**Files:**
- Create: `docs/validation/imager-camera-path.md`
- Modify: `tools/tests/test_imager_evidence_docs.py`

**Interfaces:** Consumes Task 2's device list and `docs/specs/drivers/imx462-zwo-delta.md`, `video_rkcif-zwo-delta.md`. Produces the answer to "what must a replacement imager read from the kernel, in what format and at what rate" and which open drivers already provide it.

- [ ] **Step 1: Add the entry** with headings `## Question`, `## Devices and nodes`, `## Capture setup`, `## Frame formats and sizes`, `## Rates and timing`, `## Exposure, gain and control path`, `## What the open drivers already provide`, `## Trace window`, `## Evidence`, `## Still unknown`.
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Static part.** From the binary (Task 2's REA session) and the driver specs: the V4L2 or media-controller interface the imager uses, buffer type and count, pixel formats, whether frames go through the ISP (`rkisp`) or are raw (`rkcif`), how exposure and gain are set, how the sensor mode (ROI, binning, bit depth) is chosen, and the path to the 4801 and 4800 image sockets (compare `docs/validation/image-filer-reference.md`). Read `/sys` and `/dev` listings on the unit (`/dev/video*`, `/dev/media*`, `v4l2` capabilities as readable without opening the stream).
- [ ] **Step 4: Trace window (owner-approved only).** Ask the owner for a window. With the scope indoors and parked and no motion requested: attach `strace -f -tt -e trace=ioctl,openat,mmap,read,write -p <imager pid>` for at most 60 seconds around one idle live-view start/stop issued with the `iscope_start_view` and `iscope_stop_view` requests the owner agrees to, or, if the owner declines, record that this step was not run. Keep raw output in the scratchpad; the document gets ioctl names, argument shapes and counts only. Stop at the first sign of a stalled socket or dropped frames.
- [ ] **Step 5: Run the test.** Expected: PASS.
- [ ] **Step 6: Commit** `docs/validation/imager-camera-path.md tools/tests/test_imager_evidence_docs.py` as `docs(imager): the camera data path`.

### Task 5: Reuse and licence verdicts

**Files:**
- Create: `docs/research/imager-reuse.md`
- Modify: `tools/tests/test_imager_evidence_docs.py`

**Interfaces:** Consumes Task 2's embedded components and subsystem list. Produces, per subsystem, either "reuse X (licence, GPL-3.0-compatible)", "implement from published behaviour of X" or "no open candidate", the same shape as `docs/research/phd2-reuse.md`.

- [ ] **Step 1: Add the entry** with headings `## Question`, `## Licence rules for this project`, `## Plate solving`, `## Stacking and calibration`, `## Image formats and EXIF`, `## Autofocus`, `## Polar alignment`, `## Streaming and recording`, `## Scheduler and mosaic`, `## Verdicts`, `## Evidence`, `## Still unknown`; and a check that `## Verdicts` holds a table with columns `subsystem | candidate | licence | verdict | notes`.
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Research** (WebSearch/WebFetch for published licences, nothing from ZWO's binary beyond Task 2's labels): for each subsystem, the open projects that do the same job (for example astrometry.net, ASTAP, Siril, libraw, cfitsio, OpenCV, GStreamer, live555, PHD2's focus routines), each with its licence, language and whether it can ship in a GPL-3.0 Rust workspace on armv7. State the rule used: reuse only code whose licence allows it; otherwise implement from published behaviour. Record the verdict table.
- [ ] **Step 4: Run the test.** Expected: PASS.
- [ ] **Step 5: Commit** `docs/research/imager-reuse.md tools/tests/test_imager_evidence_docs.py` as `docs(imager): reuse candidates and licence verdicts`.

### Task 6: Can Freestar take the imager over in stages?

**Files:**
- Create: `docs/validation/imager-takeover-options.md`
- Modify: `tools/tests/test_imager_evidence_docs.py`

**Interfaces:** Consumes Tasks 2 to 4. Produces the chosen staging mechanism and the on-unit proof step it needs, in the shape of `docs/validation/guider-stock-world-without-guider.md`.

- [ ] **Step 1: Add the entry** with headings `## Question`, `## How the stock world starts and restarts the imager`, `## Who talks to 4700, 4701 and 4800 and how they find it`, `## What the stock imager does if its ports or helpers differ`, `## Options`, `## Recommendation`, `## Proof on the unit`, `## Evidence`, `## Still unknown`.
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Establish the facts and write the document.** Read the supervisor (`zwoair_daemon.sh`) and unit files for how the imager is started, restarted and watched; whether its listen ports are fixed or configurable (static, from the binary; on the unit read-only); who connects (the app, the guider stand-in, the file server and image filer, the discovery daemon). Options to weigh with costs: (a) a Freestar front on 4700 that answers methods it owns and relays the rest to the stock imager on another port; (b) replace subsystem by subsystem behind the stock method table (stock calls out to Freestar helpers); (c) a full replacement with no stock imager; (d) split by function (image I/O and events first). Recommend one with the reason, and write the on-unit proof step (what to run, what to look for, how to roll back) without running it.
- [ ] **Step 4: Run the test.** Expected: PASS.
- [ ] **Step 5: Commit** `docs/validation/imager-takeover-options.md tools/tests/test_imager_evidence_docs.py` as `docs(imager): options for taking the imager over in stages`.

### Task 7: Staged roadmap and estimate

**Files:**
- Create: `docs/research/imager-roadmap.md`
- Modify: `tools/tests/test_imager_evidence_docs.py`

**Interfaces:** Consumes every earlier document. Produces the answer to "how much is left until all ZWO code is replaced", and the scope of the next plan.

- [ ] **Step 1: Add the entry** with headings `## Question`, `## Inputs`, `## What is left`, `## Stages`, `## Estimates`, `## Risks and unknowns`, `## Recommended next plan`, `## Evidence`; and a check that `## Stages` holds a table with columns `stage | what it replaces | depends on | size | proof on the unit`, and that `## Estimates` states ranges with assumptions (it must contain the word `assumes`).
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Write the roadmap** from Tasks 1 to 6: the remaining ZWO items by size, the stages in dependency order (the takeover mechanism from Task 6, the camera path from Task 4, the subsystems from Tasks 2 and 3 with reuse verdicts from Task 5), a size for each stage in the units the guider work gave (methods, lines of Rust, on-unit sessions) with a low and high figure and what each assumes, the risks (drivers that hang on unload, binary-only modules, Bluetooth, what the stock app needs), and the first stage to plan in detail.
- [ ] **Step 4: Run the test.** Expected: PASS.
- [ ] **Step 5: Run the whole suite.** `cd tools && uv run pytest -q`. Expected: all pass.
- [ ] **Step 6: Commit** `docs/research/imager-roadmap.md tools/tests/test_imager_evidence_docs.py` as `docs(imager): staged roadmap and estimate`, push, and tell the owner the estimate and the recommended next plan.
