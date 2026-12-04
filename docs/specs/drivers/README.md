# ZWO driver specs (clean-room)

Behavioural specifications for the Seestar kernel drivers that ZWO ships as
binary modules with **no public source**: `eaf` (focuser), `pwm_gpio`,
`pwrled_gpio`, `zwo-beeper`, and ZWO's revision of `imx462`. Open GPL-2.0
drivers are written from these specs, public datasheets and public GPL kernel
source only (design doc D4 and A2). Background and the module inventory:
[`docs/validation/kernel-source.md`](../../validation/kernel-source.md).

These specs are private to this repository for now.

## Clean-room rules

These are the plan's Global Constraints, verbatim
([`2026-12-02-zwo-driver-specs.md`](../../superpowers/plans/2026-12-02-zwo-driver-specs.md)):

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

### Writing a spec

- Describe what the driver does as seen from outside: device nodes, ioctls
  and their argument layouts, DT properties, GPIO and timer behaviour,
  timing, limits, and log messages. Write it so that someone who never saw the
  binary could implement it, and so that it can't be turned back into the
  original code line by line. Don't mirror the original's function structure
  or control flow.
- `{register, value}` tables and other constants are data and may be listed.
- Give each claim a label. A READ citation names the module, its version or
  sha256 prefix, and a function name or address. It must not quote code.
- Every ioctl gets its number, direction, argument size and field meanings,
  or an explicit **unresolved**.
- State the hardware safety limits the original enforces (travel, step rate,
  duty cycle). An open driver that leaves them out could damage hardware.
- Each interface lists its stock consumer (daemon and function), or "no
  consumer found".

### Where analysis output lives

Decompiler output, disassembly and DWARF dumps are produced by
`scripts/decompile_modules.py` in the separate seestar-api-research repository.
They are written beside the unpacked firmware
(`<firmware>/<version>/drivers_decompiled/<model>/<module>/`). None of it is
copied into this repository.

### Provenance statement

Each spec opens with:

> Clean-room specification. Written from analysis of ZWO's shipped binary
> module(s) listed under "Sources", observation of a unit, and public
> documentation. Contains no ZWO code. Implementations must be written from
> this document, public datasheets and public GPL source only.

## Specs

| module | spec | status | open questions |
|---|---|---|---|
| `eaf` (S50 focuser stepper) | [eaf.md](eaf.md) | draft | 5 |
| `pwm_gpio` (GPIO / heater / user ports) | [pwm_gpio.md](pwm_gpio.md) | draft | 3 |
| `pwrled_gpio` (power-button LED) | [pwrled_gpio.md](pwrled_gpio.md) | draft | 3 |
| `zwo-beeper` (buzzer; not on 7.75) | [zwo-beeper.md](zwo-beeper.md) | draft | 3 |
| `imx462` (ZWO changes vs public 00.01.00) | [imx462-zwo-delta.md](imx462-zwo-delta.md) | draft | 6 |
| `video_rkcif` (ZWO changes vs public v00.01.0a) | [video_rkcif-zwo-delta.md](video_rkcif-zwo-delta.md) | draft | 4 |
| `ak09915` (magnetometer, IIO; no public source) | [ak09915.md](ak09915.md) | draft | 5 |

Unit observations behind these specs:
[observations-2026-12.md](observations-2026-12.md). "Draft" means written
from binary analysis and observation and not yet confirmed by a second
reviewer or by exercising the hardware.

Template: [`_template.md`](_template.md).
