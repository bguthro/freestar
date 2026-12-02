# ZWO Driver Specs Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Clean-room behavioural specs for the S50 kernel drivers that have no
public source: `eaf` (focuser), `pwm_gpio`, `pwrled_gpio`, `zwo-beeper`, and
ZWO's changes to `imx462`. Open GPL-2.0 drivers can then be written from the
specs alone. Also settle whether ZWO modified `video_rkcif`.

**Architecture:** The spec authors analyse the shipped modules: they are
unstripped with DWARF, decompiled with Ghidra 12.1.4 (the
`~/dev/seestar-api-research` tooling) or REA. They cross-check what the modules
do against observation on the unit and against how the stock daemons use them.
Decompiler output stays outside this repo. The specs (behaviour, interfaces,
timing, labelled evidence) live privately in `docs/specs/drivers/` in
seestar-os. Implementers later work only from those specs, public datasheets
and public GPL source (design D4).

**Tech Stack:** Ghidra 12.1.4 headless (`~/.local/ghidra_12.1.4_PUBLIC`,
`scripts/ghidra_scripts/ExportDecompiled.java`), REA MCP
(`inspect_kernel_module`, `inspect_devicetree`), the kernel build container
from the boot-probe plan (to build public reference modules), SSH read-only on
the unit.

**Spec:** `docs/validation/kernel-source.md` (module inventory, origins,
versions); design doc `docs/superpowers/specs/2026-11-13-seestar-os-design.md`
D4 (clean-room boundary), A2 (device-internal drivers), A6 (all models).

## Global Constraints

- **Clean-room boundary (D4):**
  - Specs describe behaviour and interfaces in prose, tables and timing
    diagrams.
  - No decompiled or disassembled code and no pseudocode transliterations in
    `docs/specs/drivers/`. Short identifiers are allowed as facts: device-node
    names, ioctl numbers, DT property names, sysfs and parameter names, log
    message text.
  - Decompiler output stays under `~/dev/firmware/unpacked/<version>/drivers_decompiled/`,
    never in seestar-os.
- **Evidence labels on every claim,** as in seestar-spec `CONVENTIONS.md`:
  - **READ** (from the binary; cite the module, version and function or
    address);
  - **OBSERVED** (on the unit; give the date);
  - **INFERRED**;
  - **DOC** (public datasheet or kernel source);
  - **unresolved**.
- **Specs are private in seestar-os for now.** Use no home paths or serial
  numbers. ZWO developer names and build paths from the binaries may be cited
  as provenance.
- **Reference binaries:**
  - S50 package v3.5.0 (`iscope/others/S50/` and `iscope/others/`), which is
    byte-identical to the unit for `eaf`, `pwrled_gpio`, `imx462` and
    `video_rkcif`.
  - The unit's factory `pwm_gpio.ko` (sha256 `88ff9a77…faab`) and the v3.5.0
    S50 `pwm_gpio.ko` (`76db4e23…b8e8`). Spec both and state the differences.
  - Note any change across v2.6.1…v3.5.0 (compare the sha256 of each version
    first).
- **Device observation is read-only** unless the user approves an action.
  Moving the focuser, beeping and changing LEDs are physical actions: ask first.
- **Design for all models (A6):** each spec has a "Model variants" section
  (S30/S50P/S30 Pro builds of the same module, where they exist). Only S50 is
  spec'd in full now.
- Commit and push to seestar-os `main`. Tooling added to seestar-api-research
  follows that repo's conventions.

## Review Focus

- **A spec that a reviewer could turn back into the original source** by
  following it line by line, because it mirrors control flow: rewrite it as
  observable behaviour and timing.
- **Unknown or unstated ioctl argument layouts:** every ioctl needs its number,
  direction, argument size and field meaning, or an explicit "unresolved".
- **Interface drift between the factory and the package builds** (`pwm_gpio`):
  the spec must say which build the stock daemons rely on.
- **Hardware safety limits** (focuser travel range, step rate, PWM duty for
  heaters or LEDs): state the limits the original enforces. An open driver that
  omits them could damage hardware.
- **Consumer mismatch:** each interface entry lists the stock consumer (daemon
  and function) or "no consumer found". An unused interface is low priority.

---

### Task 1: Governance and template

**Files:**
- Create: `docs/specs/drivers/README.md`: scope, the clean-room rules (Global
  Constraints, verbatim), evidence labels, where decompiler output lives, and
  the provenance statement each spec carries.
- Create: `docs/specs/drivers/_template.md`, with these sections:
  - Purpose and hardware
  - Loading (module name, parameters, load order, `rc.local`)
  - Device-tree binding (compatible strings, properties read, defaults)
  - Userspace interface (device nodes, file operations, ioctls table, sysfs and
    parameters)
  - Behaviour (state machines, timers, timing, limits)
  - Errors and log messages
  - Consumers (stock daemon usage)
  - Model variants
  - Version history
  - Open questions
- Modify: the design doc. Rewrite A2: the device-internal drivers have **no
  public source** (`docs/validation/kernel-source.md`), so their interfaces
  come from clean-room specs in `docs/specs/drivers/` (D4 applies), not "GPL
  driver source we rebuild". Also update §3.4 and M2 to match.

- [ ] **Step 1:** Write the three files.
- [ ] **Step 2:** Check: `grep -rnE "/Users/|/home/[a-z]+/" docs/specs/drivers` finds nothing except ZWO build paths quoted as provenance.
- [ ] **Step 3: Commit** `docs(drivers): clean-room spec rules and template; revise A2`.

### Task 2: Extraction tooling (seestar-api-research)

**Files:**
- Create: `~/dev/seestar-api-research/scripts/decompile_modules.py`. For each
  `.ko` under a firmware version's `iscope*/others/**`:
  - record its sha256;
  - dump `modinfo`-equivalent fields (`.modinfo` section);
  - list sections, symbols and relocations;
  - dump DWARF compile units, functions and struct types (`pyelftools`);
  - run Ghidra headless with `ExportDecompiled.java`.
  Output goes to `<version-dir>/drivers_decompiled/<model>/<module>/`, plus an
  `index.json` of sha256s across versions.
- Test: `~/dev/seestar-api-research/scripts/test_decompile_modules.py`
  (inventory and sha-grouping on a temp tree of tiny fake ELF files; Ghidra
  mocked).

- [ ] **Step 1: Failing tests:**
  - `test_inventory_finds_ko_per_model`
  - `test_identical_binaries_grouped_across_versions`
  - `test_modinfo_parsed` (a hand-built `.modinfo` section)
- [ ] **Step 2: Run, fail; implement; run, pass.**
- [ ] **Step 3: Run it on v2.6.1…v3.5.0.** Record in the seestar-os ledger which
  modules changed between versions (sha groups). Expected: the S50 `eaf`,
  `imx462` and `video_rkcif` are stable across recent versions, matching the
  sha256 comparison above.
- [ ] **Step 4: Commit in seestar-api-research.**

### Task 3: Device observation inventory (read-only)

**Files:**
- Create: `docs/specs/drivers/observations-2026-12.md`, with **OBSERVED** facts
  from the unit:
  - `ls -l /dev` (misc and gpio nodes and their majors/minors);
  - `/sys/module/{eaf,pwm_gpio,pwrled_gpio,imx462,video_rkcif}/parameters/*`
    values;
  - `/sys/class/misc`, `/sys/class/leds`, `/sys/class/pwm`;
  - the live DT nodes for `eaf`, `leds`, `pwm`, beeper, `cam_ircut`, and
    `imx462@1a` (all properties);
  - which processes hold the nodes open (`sudo fuser -v /dev/<node>` while the
    stock daemons run);
  - `rc.local` load order and parameters.

- [ ] **Step 1:** Collect the observations (read-only commands only), and write them up with the date.
- [ ] **Step 2: Commit** `docs(drivers): observed interfaces on S50 firmware 7.75`.

### Task 4: `eaf` (focuser) spec

**Files:** Create `docs/specs/drivers/eaf.md` from the template.

- [ ] **Step 1: Analyse** S50 `eaf.ko` (v3.5.0, sha `7039f119…dd9f`) with Task 2's output. Cover:
  - the misc device name and fops;
  - every ioctl: number, argument struct from DWARF, semantics;
  - GPIO/PWM mode switching;
  - the timer period and step generation;
  - direction and enable lines;
  - position tracking;
  - limits;
  - the errors listed in the strings (e.g. "GPIO %d already in PWM mode").
- [ ] **Step 2: Consumers.** Locate the `eaf` device use in the decompiled `zwoair_imager` (v3.5.0 and 7.75): `open` path, ioctl calls and their arguments. Record it in Consumers.
- [ ] **Step 3: Model variants.** Compare with the S30 `eaf.ko` (sha group, functions and ioctls).
- [ ] **Step 4: Review check** (Review Focus):
  - every ioctl is complete or marked unresolved;
  - the limits are stated;
  - no control-flow transliteration.
- [ ] **Step 5: Commit** `docs(drivers): eaf focuser spec`.

### Task 5: `pwm_gpio` spec

**Files:** Create `docs/specs/drivers/pwm_gpio.md`.

- [ ] **Step 1: Analyse** both builds (factory `88ff9a77…`, package `76db4e23…`). Cover:
  - the interface, the channels (which GPIOs drive what: heater, fan, dew,
    other; via the DT and the consumers), and duty/period ranges;
  - an interface-difference table.
- [ ] **Step 2: Consumers.** Note which build the 7.75 and v3.5.0 daemons expect.
- [ ] **Step 3: Model variants.** Cover S30 and the 64-bit `S50 Pro` / `S30 Pro` builds; for the 64-bit ones, an interface summary only.
- [ ] **Step 4: Review check; commit** `docs(drivers): pwm_gpio spec`.

### Task 6: `pwrled_gpio` and `zwo-beeper` specs

**Files:** Create `docs/specs/drivers/pwrled_gpio.md`, `docs/specs/drivers/zwo-beeper.md`.

- [ ] **Step 1:** `pwrled_gpio` (sha `432c7108…a173`): the LED lines, patterns and timers, the interface, and its consumers (`flash_power_led`, the updater, daemons).
- [ ] **Step 2:** `zwo-beeper` (S50 v3.5.0, sha `51a018e2…9c`): the interface, tone and pattern control, and its consumers. Note that it is absent on firmware 7.75, and what provides the beeps there (for example `aplay` and sound files, per `/home/pi/ASIAIR/sound`).
- [ ] **Step 3: Review check; commit** `docs(drivers): pwrled_gpio and zwo-beeper specs`.

### Task 7: `imx462` delta spec

Depends on the boot-probe plan's Task 2 (build container and v2.2.5e tree).

**Files:** Create `docs/specs/drivers/imx462-zwo-delta.md`.

- [ ] **Step 1: Build the public driver.** Build `drivers/media/i2c/imx462.ko` from v2.2.5e with `CONFIG_DEBUG_INFO=y`.
- [ ] **Step 2: Compare the binaries.** Compare the ZWO `imx462.ko` (00.01.09, sha `df5ddeb3…11d3c4`) with the public build (00.01.00):
  - function list;
  - the register tables (mode init sequences as `{reg, val}` arrays, which are data);
  - supported modes and resolutions, frame rates, link frequencies;
  - the V4L2 controls (IDs, ranges);
  - gain/exposure handling;
  - HDR, binning and black-level settings;
  - new ioctls, `RKMODULE_*` handling, power sequencing.
- [ ] **Step 3: Write the delta spec.** Each difference is stated against the public driver: "public: X; ZWO: Y", labelled READ, with consumer use from `zwoair_imager` and `librkaiq` where visible. Register values may be listed as data (sensor programming facts, cross-checked with the IMX462 datasheet where public: DOC).
- [ ] **Step 4: Review check; commit** `docs(drivers): ZWO imx462 changes vs public 00.01.00`.

### Task 8: `video_rkcif` — modified or not?

Depends on the boot-probe plan's Task 2.

- [ ] **Step 1: Build v2.2.5e `video_rkcif.ko`** with the stock-equivalent config (boot-probe Task 3), then compare it with the stock module (sha `9f9fc634…3a62`): `.modinfo`, the function list and sizes, the strings, and the parameter list.
- [ ] **Step 2: Record the result.**
  - If equivalent: note in `docs/validation/kernel-source.md` that `rkcif` is public v0.1.10, with no spec needed.
  - If different: create `docs/specs/drivers/video_rkcif-zwo-delta.md` in Task 7's style.
- [ ] **Step 3: Commit.**

### Task 9: Index and status

- [ ] **Step 1:** In `docs/specs/drivers/README.md`, add a table: module → spec → status (draft/reviewed) → open questions count.
- [ ] **Step 2:** In `docs/validation/kernel-source.md`, update "Current status" to link the specs.
- [ ] **Step 3: Commit and push** `docs(drivers): spec index`.
