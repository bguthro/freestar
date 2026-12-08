# freestar-guider, plan 1 of 4: evidence and spec Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Settle the three unknowns the guider daemon's code depends on (where guide frames come from, how to run the stock world without the stock guider, what the four uncatalogued methods do), vendor the spec, check PHD2's licence, and write the read-only capture plan for the owner. No daemon code in this plan.

**Architecture:** Documents under `docs/validation/` and `docs/research/`, each with a pytest "document check" (required headings and evidence labels) so a deliverable cannot be left half-written; a vendored spec snapshot in `daemons/guider/spec/` like `daemons/image-filer/spec/`; one small generator script in `tools/research/` like `command_usage.py`. Static analysis uses the unit's own v3.5.0 armhf binaries (REA tools or `strings`/disassembly); the unit is touched only in Task 7, read-only, with the owner present.

**Tech Stack:** Python 3 + pytest (`tools/`, run with `cd tools && uv run pytest`), `strings`, the REA MCP tools, WebFetch for PHD2's published licence.

**Spec:** `docs/superpowers/specs/2026-12-08-guider-daemon-design.md` (approved by the owner 2026-12-08). Protocol spec: `/Users/bguthro/dev/seestar-spec` at commit `cb1c987`. Command evidence: `docs/research/command-usage.md`.

**Plans that follow (written after Task 7, because their code depends on these answers):** plan 2 server, protocol, mount driver and bridge; plan 3 the guiding workflow; plan 4 unit image, wiring, black-box tests and the on-unit plan.

## Global Constraints

- Clean room: documents describe behaviour (bytes, texts, order, timing), never ZWO code. No ZWO binary, script or capture file is committed. The guiding algorithms are PHD2's: implement from PHD2's published behaviour, and reuse PHD2 code only if Task 5 shows its licence allows it under GPL-3.0-or-later with the notices kept.
- Every claim carries a label: OBSERVED (seen on a device, with date and boot), READ (static analysis, with binary name, version and sha256), INFERRED, or unresolved. A READ claim names the function or address it came from.
- Binaries under study: the unit's `zwoair_imager` and `zwoair_guider`, firmware v3.5.0 armhf, at `~/Development/firmware/unpacked/v3.5.0/iscope/deb/out/home/pi/ASIAIR/bin/` (imager sha256 begins `00134ab9fc29296b`; record the guider's in Task 2).
- The unit (192.168.11.124, `ssh pi@`) is touched only in Task 7, under a **stock** boot, read-only: no write to `/dev/ttyS3`, no `scope_*` setter, no `set_*`, nothing that moves the mount except an action the owner performs themselves. Do not open the Seestar app to generate traffic (it upgrades a stock S50).
- Secrets and private data (licence values, Wi-Fi credentials, the owner's location, serial numbers) are never printed, saved or committed: record shapes and lengths only. Raw traces stay in the session scratchpad and are deleted after the reference document is written.
- `daemons/guider/spec/` is copied, never edited (CC0, upstream `zmerlynn/seestar-spec`): report gaps, do not patch.
- Standing rules: commit and push straight to main; commit trailer exactly `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` then `Claude-Session: https://claude.ai/code/session_01VrJF2bf1Rxr9UmxmVEEKmF`; `git add` only named paths (a build directory was committed once by `git add -A`).

## Review Focus

- A capture that disturbs the mount: `strace` on the stock guider slows it, and goto/park are timing-sensitive. Capture idle polling only unless the owner chooses an action, and stop at the first sign of a stall (Task 6, 7).
- Private data in a capture (location in `set_user_location`/`scope_get_location`, serial, licence): shapes only in the reference document (Task 6, 7).
- A static finding written up as fact: each needs its label, binary version and function, and "Still unknown" must list what could not be shown (Tasks 2 to 5).
- Designing a host frame replay before the frame source is known (Task 2 gates plan 3).
- Silent upgrade of the stock world by anything run on the unit (Task 7).

## Interfaces (documents later plans consume)

- `daemons/guider/spec/` (snapshot, Task 1).
- `docs/validation/guider-frame-source.md` (Task 2): mechanism, direction, format, rate, host-replay needs.
- `docs/validation/guider-stock-world-without-guider.md` (Task 3): the chosen mechanism and its on-unit proof step.
- `docs/validation/guider-imager-requests.md` and `docs/validation/guider-gaps-for-seestar-spec.md` (Task 4).
- `docs/research/phd2-reuse.md` (Task 5): licence verdict and the method-to-PHD2 map.
- `docs/superpowers/plans/2026-12-08-guider-reference-capture.md` (Task 6) and, after Task 7, `docs/validation/guider-reference.md`.

---

### Task 1: Vendor the spec snapshot

**Files:**
- Create: `daemons/guider/spec/` (copy), `daemons/guider/spec/REVISION`
- Test: `tools/tests/test_guider_spec_snapshot.py`

**Interfaces:** Produces `daemons/guider/spec/catalog/{guider,serial-bridge,common}/` and `spec/{guider,transport,auth,control}/` that plans 2 and 3 cite.

- [ ] **Step 1: Write the failing test** `test_the_guider_spec_snapshot_is_complete_and_pinned`: `REVISION` contains `cb1c987` and `CC0`; `catalog/guider/methods/` has exactly 93 `.yaml` files, `catalog/guider/events/` 33; `catalog/serial-bridge/`, `catalog/common/schemas/` exist; `spec/guider/` holds `index.md`, `guiding.md`, `mount-serial-commands.md`, `serial-bridge.md`; `spec/transport/ports.md`, `spec/control/{errors,mount-and-motion,session-handshake,events-overview}.md` and every file of `spec/auth/` exist; `LICENSE` exists.
- [ ] **Step 2: Run it.** `cd tools && uv run pytest -q tests/test_guider_spec_snapshot.py`. Expected: FAIL (no such directory).
- [ ] **Step 3: Copy** the paths above from `/Users/bguthro/dev/seestar-spec` (`git -C` it first: HEAD must be `cb1c987`; if not, stop and ask) into `daemons/guider/spec/` keeping the relative layout (`catalog/...`, `spec/...` becomes `guider/`, `transport/`, `auth/`, `control/` at the top, as the image-filer snapshot does), plus `LICENSE`; write `REVISION` in the image-filer's format (source URL, licence, commit, date 2026-12-08, the list of copied paths, the "do not edit" sentence).
- [ ] **Step 4: Run the test.** Expected: PASS.
- [ ] **Step 5: Commit** `daemons/guider/spec tools/tests/test_guider_spec_snapshot.py` with message `docs(guider): vendor the seestar-spec snapshot at cb1c987`.

### Task 2: Where guide frames come from (static)

**Files:**
- Create: `docs/validation/guider-frame-source.md`, `tools/tests/test_guider_evidence_docs.py`

**Interfaces:** Produces `tools/tests/test_guider_evidence_docs.py::REQUIRED: dict[str, list[str]]` mapping a document path (repo-relative) to the headings it must contain, and test `test_each_evidence_document_has_its_headings_and_a_label` that checks every entry exists, has each heading, and contains at least one of `READ`, `OBSERVED`, `INFERRED`. Later tasks add their document to `REQUIRED` first.

- [ ] **Step 1: Write the failing test** with `REQUIRED` holding the frame-source document and these headings: `## Question`, `## Mechanism`, `## Direction and trigger`, `## Frame format`, `## Rate and size`, `## What a host replay needs`, `## Evidence`, `## Still unknown`.
- [ ] **Step 2: Run it.** Expected: FAIL (document missing).
- [ ] **Step 3: Establish the facts** and write the document. Questions, each answered or listed under "Still unknown": (a) how does a frame get from the imager to the guider's `GuideCamera::Capture` (the guider links no camera library; its camera classes are `ScopeOnCamera` and `CameraSimulator`; it calls `memfd_create`)? Start from cross-references to `memfd_create`, `GuideCamera::Capture`, `Guider::GetStarImage` and `socket_json_guider_server_binary::begin_streaming` in the guider, and from the imager's connections and any code that produces a frame for the guider; (b) who creates and who opens the channel, and is it per frame or per session; (c) pixel format, bit depth, geometry, and whether the full frame or a crop travels; (d) rate and size; (e) what a host test would have to feed. Record both binaries' sha256 in `## Evidence`.
- [ ] **Step 4: Run the test.** Expected: PASS.
- [ ] **Step 5: Commit** `docs/validation/guider-frame-source.md tools/tests/test_guider_evidence_docs.py`.

### Task 3: Running the stock world without the stock guider (static)

**Files:**
- Create: `docs/validation/guider-stock-world-without-guider.md`
- Modify: `tools/tests/test_guider_evidence_docs.py` (add the entry first)

**Interfaces:** Consumes `REQUIRED`. Produces the chosen mechanism (one of: a start-up path that omits the guider; a stub standing in for `/home/pi/ASIAIR/bin/zwoair_guider` that execs `freestar-guider`; another, with the reason) and the on-unit proof step plan 4 and Task 7 reuse.

- [ ] **Step 1: Add the entry** with headings `## Question`, `## How the stock world starts and restarts the guider`, `## What the stock imager does when 4400 is unavailable or answers differently`, `## Options`, `## Recommendation`, `## Proof on the unit`, `## Evidence`, `## Still unknown`.
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Write the document** from `docs/research/stock-host-contract.md`, the port-carving probe plan and result (`docs/superpowers/plans/2026-12-07-port-carving-probe.md`), the `freestar-stock-world` unit in `os/overlay/`, and the stock `zwoair_daemon.sh` (does it respawn the guider, how, and how fast); and from the imager's guider client (what it does on connect failure, the 10 s relay timeout, `Version` greeting, `speed_move_ratio` on connect). State the recommendation and what would disprove it.
- [ ] **Step 4: Run the test.** Expected: PASS.
- [ ] **Step 5: Commit** the document and the test file.

### Task 4: The imager's requests, and the gaps to report

**Files:**
- Create: `tools/research/imager_requests.py`, `tools/tests/test_imager_requests.py`, `docs/validation/guider-imager-requests.md`, `docs/validation/guider-gaps-for-seestar-spec.md`
- Modify: `tools/tests/test_guider_evidence_docs.py`

**Interfaces:** Consumes `tools/research/command_usage.py` (`request_names`, `exact_names`). Produces `imager_requests.destination(name: str, guider_strings: set[str], catalog: set[str]) -> str` returning one of `"guider (catalogued)"`, `"guider (NOT in catalog)"`, `"imager or elsewhere"`; and `imager_requests.render(rows) -> str`.

- [ ] **Step 1: Write the failing tests** in `tools/tests/test_imager_requests.py`: `destination("dither", {"dither"}, {"dither"}) == "guider (catalogued)"`; `destination("get_setting", {"get_setting"}, set()) == "guider (NOT in catalog)"`; `destination("open_camera", set(), set()) == "imager or elsewhere"`; `render` output has one table row per name and a header naming the imager sha256. Add both documents to `REQUIRED` (`guider-imager-requests.md`: `## Inputs`, `## Requests`, `## Limits`; the gaps file: `## Methods the guider registers that the catalog lacks`, `## Differences between the 32-bit and 64-bit builds`, `## Events the imager consumes`, `## Wide camera and speed_move_ratio`, `## Notes for the maintainers`).
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** `tools/research/imager_requests.py` (CLI like `command_usage.py`: `--spec`, `--firmware`, `--out`) and generate `docs/validation/guider-imager-requests.md`: every request name the imager hard-codes (61 on v3.5.0) with its template, destination, and the catalog card or "none". Write the gaps document: `get_app_state`, `get_setting`, `set_setting`, `test_connection`, `get_fov`, `get_device_state`, `scan_am5` as the imager sends them, what each template implies, and `flip_calibration` (sent by the imager and catalogued, but not among the 32-bit guider's strings: check the 64-bit build in `iscope_64`). Also the six events the imager consumes itself (`MoveByAngle`, `GuideStarLostTooMuch`, `MountConnection`, `AutoOpenCamera`, `AppStateChange`, `MountMode`: exact members and when each is sent, from the spec's event cards and the imager's handlers), and what `cam_id`, `pix_scale` and `sel_wide_cam` in the `speed_move_ratio` template imply (is a wide-camera mode something the daemon must keep).
- [ ] **Step 4: Run the tests.** Expected: PASS.
- [ ] **Step 5: Commit** the named files.

### Task 5: PHD2's licence and the method-to-PHD2 map

**Files:**
- Create: `docs/research/phd2-reuse.md`
- Modify: `tools/tests/test_guider_evidence_docs.py`

**Interfaces:** Produces the licence verdict and, per v1 guiding method (`loop`, `find_star`, `guide`, `dither`, `stop_capture`, `flip_calibration`, `get_flip_calibration`, `set_connected`/`get_connected`, `speed_move_ratio`, the settle logic), the PHD2 component it corresponds to and the parameters and defaults the spec fixes (`guiding.md` R28 to R34a).

- [ ] **Step 1: Add the entry** with headings `## Licence (checked 2026-12-08)`, `## Verdict`, `## Method to PHD2 map`, `## Parameters and defaults fixed by the spec`, `## Evidence`, `## Still unknown`; the test also requires the text `https://github.com/OpenPHDGuiding/phd2`.
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Write the document.** Fetch PHD2's licence text and a source file's copyright header from the upstream repository and quote the licence name exactly; state whether code can be reused in a GPL-3.0-or-later crate and what notices it needs; the verdict is one of "reimplement from behaviour only" or "reuse allowed with notices X", and says which. Build the map from the spec and PHD2's published documentation.
- [ ] **Step 4: Run the test.** Expected: PASS.
- [ ] **Step 5: Commit.**

### Task 6: The read-only capture plan

**Files:**
- Create: `docs/superpowers/plans/2026-12-08-guider-reference-capture.md`
- Modify: `tools/tests/test_guider_evidence_docs.py`

**Interfaces:** Consumes the open questions of Tasks 2 to 4. Produces the checklist Task 7 runs and the outline of `docs/validation/guider-reference.md`.

- [ ] **Step 1: Add the entry** with headings `## Preconditions (owner present)`, `## Tools on the unit`, `## Captures`, `## What is never recorded`, `## Stop conditions`, `## Reference document outline`; the test also requires the phrases `stock boot`, `read-only`, `no write to /dev/ttyS3` and `owner present`.
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Write the plan.** Cover: check whether `strace` and `tcpdump` exist on the unit (if neither, stop and ask before installing anything); capture A, idle (the stock guider's reads and writes on `/dev/ttyS3` and its loopback 4400/4500 traffic for a fixed few minutes); capture B, one action the owner chooses and performs (park or goto, on their own app session or the mount's own controls; never started by us); capture C, read-only getters sent by us over a loopback-forwarded connection to 4400 (list them: `test_connection`, `get_connected`, `scope_get_equ_coord`, `scope_get_state`, `scope_is_moving`) to record exact reply texts; the stock imager's own behaviour across a guider restart if the owner agrees. Stop at the first stall of the mount or the app. Redact location, serial and licence; record shapes, lengths and texts only.
- [ ] **Step 4: Run the test.** Expected: PASS.
- [ ] **Step 5: Commit.**

### Task 7: Run the capture (STOP: needs the owner present and their go)

**Files:**
- Create: `docs/validation/guider-reference.md`
- Modify: `tools/tests/test_guider_evidence_docs.py`

- [ ] **Step 1: Stop and ask the owner** for a stock-boot session. Do not reboot or start anything without their go.
- [ ] **Step 2: Add the entry** for the reference document with the outline's headings from Task 6, and run the test. Expected: FAIL.
- [ ] **Step 3: Run captures A to C** exactly as the capture plan says, writing raw output only to the scratchpad; then write the reference document (structure, texts, lengths, timing; checksums only of non-secret payloads), delete the raw files, and confirm by search that no coordinate, serial or licence value is in the document.
- [ ] **Step 4: Run the test.** Expected: PASS. Also run the whole suite: `cd tools && uv run pytest -q`. Expected: all pass.
- [ ] **Step 5: Commit** the document and test, update `daemons/README.md`'s guider row to "evidence and spec done, build plans next", and write plans 2 to 4 from the answers.
