# `eaf`: GPIO pulse generator for the focuser stepper

> Clean-room specification. Written from analysis of ZWO's shipped binary
> module(s) listed under "Sources", observation of a unit, and public
> documentation. Contains no ZWO code. Implementations must be written from
> this document, public datasheets and public GPL source only.

Status: draft. Labels: **READ**, **OBSERVED** (date), **INFERRED**, **DOC**,
**unresolved** (see [README](README.md)).

## Sources

| build | file | sha256 | `.modinfo` |
|---|---|---|---|
| S50, packages v2.6.1–v3.5.0 (unchanged), and the unit (7.75) | `iscope/others/S50/eaf.ko` | `7039f119c5c3…` | license GPL, author JerryCui, description "Eaf pwm driver", vermagic `4.19.111 SMP preempt mod_unload ARMv7 p2v8` |
| S30, packages v2.6.1–v3.5.0 (unchanged) | `iscope/others/S30/eaf.ko` | `1009ab3cd963…` | description "Eaf PWM driver V2" (see [Model variants](#model-variants)) |

Provenance (READ, DWARF): one source file, `eaf.c`, built out of tree
(`…/zwo/sdk/eaf_ko/eaf.c`). Consumer analysis: `zwoair_imager` from package
v3.5.0 (symbols present), cross-checked against v3.2.0, the version on
firmware 7.75.

## Purpose and hardware

The driver knows nothing about focusers. It takes a list of GPIOs from the
device tree and exposes each one as a numbered **channel**. Each channel can be:

- **an input** (mode 0);
- **a static output** (mode 1);
- **a software square-wave generator** (mode 2, "PWM"), driven by a
  high-resolution timer, which emits a set number of pulses and then stops.

The focuser motion logic (position, direction, speed, limits) lives in
userspace (`zwoair_imager`). (READ)

On the S50, the focuser motor is a stepper behind an external driver chip,
controlled through these channels (INFERRED from consumer use; the driver
chip is **unresolved**):

| channel | S50 pin (see [observations](observations-2026-12.md)) | role (from `zwoair_imager`) |
|---|---|---|
| 3 | GPIO3_A7 | **STEP**: pulse train, mode 2 (READ) |
| 6 | GPIO3_B2 | **DIR**: 0 = towards higher positions, 1 = towards lower (READ) |
| 10 | GPIO3_C1 | **ENABLE, active-low**: 0 while moving, 1 when idle (READ). ENABLE high blocks steps: with it high, 20 + 20 STEP pulses at 1.5 ms produced no motion or sound; a normal move with ENABLE low was clearly noticed (OBSERVED 2026-12-03) |
| 8 | GPIO3_B4 | input; never read by the S50 code path (READ). Probably a reference or home sensor (INFERRED, by comparison with the S30) |
| 2, 4, 5, 7, 11 | GPIO3_A6, B0, B1, B3, C2 | static outputs, set to 0 at open (READ); purpose **unresolved** (likely driver-chip mode or microstep pins) |
| 9, 12 | GPIO3_C0, GPIO3_C3 | static outputs, set to 1 at open (READ); purpose **unresolved** |
| 0, 1 | GPIO3_A4, A5 | not used on S50 (left as inputs) (READ) |

Pin cross-check: the channel index is the position in the DT `gpios` list. At idle on 7.75, channels 9,
10 and 12 read high and the others low, matching the levels above (OBSERVED
2026-12-02).

## Loading

- Module `eaf`, no parameters (READ; OBSERVED 2026-12-02).
- Loaded by `/etc/rc.local` with `insmod …/drivers/misc/eaf.ko`, after
  `pwm_gpio` and before `pwrled_gpio` (OBSERVED).
- Platform driver name `zwo-eaf`; OF match `zwo,eaf` (READ).

## Device-tree binding

Evidence for this section: READ, `eaf.ko` `7039f119…` v3.5.0, `pwm_gpio_dev_probe`.

| property | required | meaning |
|---|---|---|
| `compatible = "zwo,eaf"` | yes | |
| `gpios` | yes | the channel list, in order (count = number of phandle entries, using `#gpio-cells`). Flags in the specifier are **ignored**: all I/O is raw (READ) |
| `pinctrl-names = "default"`, `pinctrl-0` | yes | the `default` state is selected at probe. Probe fails if it is missing (READ) |

No other properties are read (READ). The S50 node is in the
[observations](observations-2026-12.md#eaf-compatible--zwoeaf).

Probe behavior (READ):
- No OF node, or zero GPIOs: probe fails with `-EINVAL` and logs "of node
  failed".
- Each GPIO is requested as an input, with the platform device name as its
  label, and the channel starts in mode 0.
- A GPIO that can't be resolved or requested is logged and skipped; probe
  continues. An open driver should fail the probe instead, or mark that channel
  unusable.
- If allocation, pinctrl lookup or misc registration fails, probe fails with
  that error.

## Userspace interface

### Device node

Evidence for this section: READ, `pwm_gpio_misc_open`, `pwm_gpio_misc_release` (the eaf build keeps ZWO's `pwm_gpio_*` function names).

| node | type | minor | mode | file operations |
|---|---|---|---|---|
| `/dev/eaf-misc` | misc | dynamic (55 observed) | `0666` (OBSERVED; set by udev or the misc mode, **unresolved** which) | open, release, `unlocked_ioctl` |

- **Open:** any number of opens is allowed; all share one global channel table.
  It logs "misc device opened 1" (READ).
- **Release:** it logs "misc device released." and does **not** stop running
  pulse trains (READ).
- **No read or write** (READ: the file operations have open, release and `unlocked_ioctl` only).

### ioctls

Evidence for this section: READ, `pwm_gpio_misc_ioctl`, `pwm_gpio_disable` (numbers also checked in the disassembly); structure layouts from DWARF.

Magic `'E'` (0x45). Every command first reads a `u32 index` from the start of
the argument and rejects it with `-EINVAL` ("index out of range") if it is ≥
the channel count (READ). Command numbers 0 and above 8 are rejected with
`-EINVAL` ("number failed"); a wrong magic gives `-EINVAL` ("magic failed").
Any other unknown command also gives `-EINVAL`. A failed user copy gives
`-EFAULT` (READ).

Argument structures (little-endian `u32` fields, READ from DWARF):

- `work_mode` (12 bytes): `index`, `mode`, `cntr`
- `gpio_level` (8 bytes): `index`, `level`
- `pwm_param` (20 bytes): `index`, `period_ns`, `duty`, `cntr`, `backlash`

| # | number | encoding | arg | semantics |
|---|---|---|---|---|
| 1 | `0x800C4501` | `_IOR('E',1,12)` | `work_mode` out | **GET_MODE.** Returns the channel's mode (0/1/2) and, in `cntr`, the **remaining** counted pulses of the current or last pulse train (READ) |
| 2 | `0x400C4502` | `_IOW('E',2,12)` | `work_mode` in | **SET_MODE.** `mode` 0 makes the line an input; `mode` 1 makes it an output driven **low**. If the requested mode equals the current one, nothing happens. Leaving mode 2 stops the pulse train first. Other `mode` values are accepted and do nothing. `cntr` is ignored. Returns 0 (READ) |
| 3 | `0x80144503` | `_IOR('E',3,20)` | `pwm_param` out | **GET_PWM.** Returns the stored `period_ns`, `duty`, `cntr` (the **configured** count) and `backlash` (READ) |
| 4 | `0x40144504` | `_IOW('E',4,20)` | `pwm_param` in | **SET_PWM.** First stops any pulse train on the channel and returns the line to **input**, mode 0 (see STOP). Then, if `duty` ≤ 100, stores `period_ns`, `duty`, `backlash`, and the count (`cntr` = 0 means "unlimited", stored as 0xFFFFFFFF). Otherwise it returns `-EINVAL` ("period_ns = %d, duty = %d") and stores nothing (READ) |
| 5 | `0x40044505` | `_IOW('E',5,4)` | `u32 index` | **START.** Rejected with `-EINVAL` if the channel is already in mode 2 ("GPIO %d already in PWM mode"), if the stored `period_ns` is 0, or if `duty` is not 1–100 ("period_ns = %d, duty_cycle = %d"). Otherwise it starts a pulse train (see [Behavior](#pulse-train)) and returns 0 (READ) |
| 6 | `0x40044506` | `_IOW('E',6,4)` | `u32 index` | **STOP.** If in mode 2, cancels the timer. In every case it then sets the line to **input** and the mode to 0. The ioctl's **return value** is the number of counted pulses completed (configured count minus remaining) when a train was stopped, otherwise 0 (READ). This also applies to a train that ended by itself (still mode 2, remaining 0): STOP then returns the configured count, for example 20 (OBSERVED 2026-12-02). After a STOP mid-train, GET_MODE keeps the remaining count: a train of 400 stopped after 66 returned 66, then reported mode 0 with remaining 334 (OBSERVED 2026-12-02) |
| 7 | `0x40084507` | `_IOW('E',7,8)` (encoded as write, but also copies the result back) | `gpio_level` in/out | **GET_LEVEL.** Mode 2 gives `-EINVAL` ("NOT in GPIO mode"). In mode 0, reads the raw line level (and logs "GPIO[%d] = %d"). In mode 1, returns the last level written. The result is written back into `level` (READ) |
| 8 | `0x40084508` | `_IOW('E',8,8)` | `gpio_level` in | **SET_LEVEL.** Only in mode 1, otherwise `-EINVAL` ("NOT in GPIO OUTPUT mode"). Drives the raw line to 1 if `level` ≠ 0, else to 0 (READ) |

An open driver must keep these numbers, sizes and semantics, including STOP's
return value and SET_PWM's side effect of making the line an input, because
the stock daemon relies on them.

### sysfs and module parameters

None (READ, OBSERVED).

## Behavior

Evidence for this section: READ, `pwm_gpio_misc_ioctl` (START/STOP), `pwm_gpio_timer_func` (edges, counting, ramp), `pwm_gpio_dev_remove`.

### Channel modes

| mode | line | entered by |
|---|---|---|
| 0, input | input | probe; SET_MODE 0; SET_PWM; STOP |
| 1, output | output, raw level as last set | SET_MODE 1 (starts low) |
| 2, pulse | output, toggled by a timer | START |

### Pulse train

When START succeeds (READ; the timing constants were checked in the
disassembly):

1. The line becomes an output and goes **high** immediately; the mode becomes 2.
2. **Working period** = max(`period_ns`, 1,000,000 ns). A requested period
   shorter than 1 ms starts at 1 ms and ramps down (step 6).
3. Each period is a high phase of `duty` × ⌊working period / 100⌋ ns, then a
   low phase of (100 − `duty`) × ⌊working period / 100⌋ ns. The observable
   effect of the rounding: a period that isn't a multiple of 100 ns comes out
   slightly short.
4. Counting happens at the end of each low phase, before the next rising edge:
   - while backlash pulses remain, one is consumed and the train continues;
   - otherwise one counted pulse is consumed, and if none remain, the train
     **ends**: the timer stops and the line stays **low** as an output.

   So a train with count N and backlash B produces **N + B** high pulses, and
   the B backlash pulses come first. Backlash is not included in the remaining
   count reported by GET_MODE or STOP.
5. When a train ends by itself, the channel **stays in mode 2** with a
   remaining count of 0. "Moving" means mode 2 with a remaining count ≠ 0.
   Starting again requires SET_PWM (or STOP) first; START alone fails with
   "already in PWM mode". The stock daemon always sends SET_PWM before START.
6. **Ramp:** while the working period is longer than `period_ns`, every time
   (pulses started since the last change) × (working period) exceeds
   1,000,000 ns, the working period shrinks by **1,000 ns** and that pulse
   count restarts. At 1 ms this works out to about one 1 µs decrement per
   millisecond of motion, until the requested period is reached.

   **Refined (OBSERVED 2026-12-02):** the rate sentence above doesn't match
   the hardware. 400 pulses at a requested 0.5 ms took **359.0 / 359.9 ms**
   on stock (two runs, polled every ~1 ms). That fits a 1 µs decrement on
   **every second pulse**: after a change the pulse count restarts at 0, so
   at about 1 ms it takes two pulses to exceed 1,000,000 ns. That is roughly
   one decrement per 2 ms near 1 ms. A model that steps on every pulse gives
   319 ms. The open driver's model gives 359.1 / 359.3 ms on the unit (see
   [open-drivers](../../validation/open-drivers.md), Ruling 11). Pulses
   400–1000 of the ramp were not measured. The full ramp from 1 ms to 0.5 ms
   (about 1000 pulses, about 750 ms) is INFERRED from that model, which fits
   this one measured point.
7. The timer is a relative `CLOCK_MONOTONIC` hrtimer, re-armed from its own
   expiry time, so it doesn't drift. If it ever fires while the channel isn't
   in mode 2, it stops and logs "NOT in PWM mode, stop timer now." (READ)

Timing diagram (`duty` = 50, as the S50 focuser uses):

```
STEP  ┐▔▔▔▔┐____┌▔▔▔▔┐____┌▔▔ … ▔▔┐____   (N + B pulses, then low)
      START   ↑ count / backlash checked here (end of each low phase)
```

### Limits the driver enforces

Only `duty` ≤ 100 (and 1–100 at START), `period_ns` ≠ 0 at START, and a
valid channel index (READ). The driver has **no** travel limit, minimum
period, maximum count or rate limit. With an unlimited count (0) a train runs
until STOP or module removal.

The focuser's safety limits live in the consumer and must be kept by any
replacement userspace (READ, `zwoair_imager`):

- **travel** clamped to positions 0–2600 (`0xA28`) steps;
- **step periods** fixed to 1.5 ms, 1.0 ms or 0.5 ms (speed modes 0–2), duty
  50 %. The 0.5 ms speed relies on the driver's ramp from 1 ms;
- **ENABLE** de-asserted (high) whenever motion ends or stops.

An open driver may add its own minimum period and maximum count as a guard.
It must not change these semantics.

### Observed on the unit (2026-12-02)

Firmware 7.75, `zwoair_imager` running. The focuser was moved +100 steps and
back through the app's `move_focuser` RPC (via seestar_alp), from position
1563 to 1663 and back to 1563. Meanwhile a second opener sampled the STEP,
DIR and ENABLE line states (`/sys/kernel/debug/gpio`) and the read-only
GET_MODE and GET_PWM ioctls about every 7 ms. (OBSERVED)

| | before | move +100 | move −100 |
|---|---|---|---|
| GET_PWM `period_ns`, `duty`, count, `backlash` | 1,500,000, 50, 1563, 0 (from an earlier move) | 1,500,000, 50, 100, 0 | same |
| DIR (ch 6, mode 1) | low | **low** (towards higher positions) | **high** (towards lower) |
| ENABLE (ch 10, mode 1) | high (idle) | **low** while moving, high again about 0.85 s after the train ends | same |
| STEP (ch 3) | mode 2, remaining 0, line low | remaining count falls 100 → 0 in about 0.15 s, line toggling | same |

This confirms, on the hardware:

- the channel roles and DIR polarity in [Purpose and hardware](#purpose-and-hardware);
- that the imager sends SET_PWM (here with speed mode 0, 1.5 ms) and START for
  each move, with no backlash on these moves;
- 100 pulses at 1.5 ms take about 0.15 s (no ramp: the period is above 1 ms);
- after a train ends by itself the channel **stays in mode 2** with remaining
  count 0 and STEP low ([Pulse train](#pulse-train) items 4–5);
- ENABLE is de-asserted after motion ends, and DIR keeps its last level;
- a second open of `/dev/eaf-misc` and read-only ioctls do not disturb a
  running train.

The 7 ms sampling cannot resolve single 0.75 ms pulses, so pulse widths and
the exact count of edges were not measured; the remaining count from GET_MODE
is the evidence for the count.

### Module removal

Every channel is stopped and returned to input, and the misc device is removed
(READ). Its log message is "exit.".

## Errors and log messages

All messages are `printk` with a `[function:line]` prefix and `\r\n` endings
(READ).

| message text | condition | errno |
|---|---|---|
| `Error, magic failed.` | ioctl type ≠ `'E'` | `-EINVAL` |
| `Error, number failed.` | ioctl number 0 or > 8 | `-EINVAL` |
| `Error, index out of range, %d.` | index ≥ channel count | `-EINVAL` |
| `Error, copy from user failed.` / `copy to user failed.` | user copy fault | `-EFAULT` |
| `Error, period_ns = %d, duty = %d` | SET_PWM with duty > 100 | `-EINVAL` |
| `Error, GPIO %d already in PWM mode.` | START in mode 2 | `-EINVAL` |
| `Error, period_ns = %d, duty_cycle = %d` | START with period 0 or duty not 1–100 | `-EINVAL` |
| `Error, GPIO %d NOT in GPIO mode.` | GET_LEVEL in mode 2 | `-EINVAL` |
| `Error, NOT in GPIO OUTPUT mode.` | SET_LEVEL outside mode 1 | `-EINVAL` |
| `GPIO[%d] = %d` | GET_LEVEL in mode 0 (informational) | — |
| `Error, NOT in PWM mode, stop timer now.` | timer fires outside mode 2 | — |
| `misc device opened 1` / `misc device released.` | open / release | — |
| `got GPIOS %d.`, `Error, of node failed.`, `Error, out of memory.`, `Error, get GPIO %d failed, %d.`, `Error, request GPIO %d failed, %d.`, `Error, pinctrl get failed.`, `Error, get keys state failed`, `Error, Eaf misc register failed.`, `exit.` | probe and remove | as described above |

An open driver doesn't need to reproduce the log text. Nothing parses it
(no consumer found).

## Consumers

**Saved position** (READ 2026-12-29, the same binary): the logical position is kept in memory and written to
`/home/pi/.ZWO/eaf.xml` (`position`) about a second after it last changed; `backlash` and `direction` are read from the same file
at open. The maximum is 2600. On the unit the file holds position 1563 and direction 1, and no `backlash`.

**Homing** (READ 2026-12-29, the same binary's disassembly; the S50's main focuser). Once a boot (marked by `/tmp/zwo/eaf_inited`), when
the focuser is opened:

1. twice: take the position to be 2600 **without moving**, then move to 0 at speed mode 2 (so 2600 steps toward lower, both times);
2. move to the stored focus position, `setting2/imager/focuser/focal_pos` of the imager's settings (not `eaf.xml`'s), at speed mode 0;
3. write the mark.

Either move failing ends it with no mark. The stepper has no end switch: a pass that reaches the stop early stalls against it. The imager
writes `focal_pos` after an autofocus and when a setting sets it, not on a manual move.

`zwoair_imager` (v3.5.0 READ; v3.2.0 has the same device path, all eight ioctl
numbers and the same speed table, READ by byte search; holds `/dev/eaf-misc`
open at idle, OBSERVED 2026-12-02):

- **Open.** Opens `/dev/eaf-misc` read-write and loads `position`, `backlash`
  and `direction` from `eaf.xml`. Then it sets channel 8 to input, sets
  channels 2, 4, 5, 6, 7, 9, 10, 11 and 12 to output, and drives 9, 10 and 12
  high and 2, 4, 5, 7 and 11 low. ENABLE (10) is high, so the motor is off.
- **Move to target** (speed mode 0–2):
  - refuses if already moving, if the target is outside 0–2600, or if the
    speed mode is > 2;
  - sets DIR (6); drives ENABLE (10) low;
  - sends SET_PWM on channel 3 with the speed's period, duty 50, count = steps,
    and backlash = the stored backlash only if the direction differs from the
    last move (otherwise 0); then START on channel 3;
  - updates its position counter immediately, to the target.
- **Is-moving.** GET_MODE on channel 3: moving = mode 2 and `cntr` ≠ 0. On the
  first "not moving" after a move it drives ENABLE high.
- **Stop.** STOP on channel 3, then ENABLE high.
- **Close.** STOP on 3; GET_MODE on 3, correcting the stored position by the
  remaining count; ENABLE high; closes the fd. Saves `position` and
  `direction` to `eaf.xml`.

`air_ble` does not open `/dev/eaf-misc` (OBSERVED).

## Model variants

- **S30** (`1009ab3cd963…`, "Eaf PWM driver V2", READ):
  - the same channel model and per-channel state, plus a **reference GPIO**
    per channel;
  - `pwm_param` grows to 24 bytes, adding `ref_gpio_num` at offset 20, so
    SET_PWM is `0x40184504` and GET_PWM is `0x80184503`. The other six
    numbers are unchanged;
  - new messages: "get refer gpio index failed!" and "GPIO:%d, Reach
    restricted position, stop!". So the S30 stops a train in the driver when
    a limit or reference input becomes active; the exact condition is
    **unresolved** (to be specified from its decompilation);
  - its consumer uses more channels (13, 14 and 15 appear in the S30 open
    sequence), so the S30 DT has more `gpios`.
- **32-bit `S30P` folder** (v2.6.1–v3.3.1, likely pre-release hardware; see the naming note below): no `eaf.ko`. It ships `dw9800-vcm.ko`,
  and `zwoair_imager` has a `dw9800` (I²C voice-coil) focuser back end for
  camera id 1 and an S30P path (READ). Out of scope here.
- **64-bit `S30 Pro` / `S50 Pro`** (v3.4.0+): no `eaf.ko` either; their focuser
  path is not analyzed.
- Naming: the shipping **S30 Pro and S50 Pro are 64-bit** (`iscope_64`, Linux 6.1 aarch64; owner's statement, consistent with the packages). The 32-bit packages v2.6.1–v3.3.1 also carry **`S30P` / `S50P`** folders (imx585/imx586 sensors, `dw9800` focus motor), and the 32-bit update script handles a unit reporting itself as `S30P` (READ, `update_package.sh`). These folders disappear in v3.4.0, when the 64-bit Pro packages appear, so they most likely served pre-release 32-bit Pro hardware (INFERRED); no shipping 32-bit Pro model is known.

## Version history

The S50 `eaf.ko` is byte-identical in every package from v2.6.1 to v3.5.0 and
on the unit (`7039f119c5c3…`, READ). The S30 build is likewise unchanged
across those versions.

## Open questions

- The stepper driver chip, and the roles of channels 2, 4, 5, 7, 9, 11 and 12
  (likely microstep, sleep or reset pins). Board inspection or the chip
  datasheet would settle it.
- Channel 8: is it a home sensor on the S50, unused in software?
- Whether the `0666` mode on `/dev/eaf-misc` comes from the driver or a udev
  rule.
- The S30's reference-GPIO stop condition.
- Steps per focuser revolution and per mm of travel (for the 0–2600 range).
